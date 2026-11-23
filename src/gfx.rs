//! Minimal Vulkan 2D sprite renderer built directly on `ash`.
//!
//! The whole frame is a single triangle list of textured quads. Two textures
//! are used: the tile atlas and the bitmap font atlas, so the frame is two
//! draw calls over one vertex buffer.

use std::ffi::{CStr, c_char};

use ash::vk;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::render::{ATTR_DESC, Vertex};

const MAX_FRAMES: usize = 2;

pub const VIRTUAL_W: u32 = 640;
pub const VIRTUAL_H: u32 = 400;

struct Texture {
    image: vk::Image,
    view: vk::ImageView,
    memory: vk::DeviceMemory,
}

struct DynBuffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: *mut u8,
    size: usize,
}

pub struct Gfx {
    _entry: ash::Entry,
    instance: ash::Instance,
    surface_loader: ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    physical: vk::PhysicalDevice,
    device: ash::Device,
    swapchain_loader: ash::khr::swapchain::Device,
    queue: vk::Queue,
    queue_family: u32,

    swapchain: vk::SwapchainKHR,
    format: vk::Format,
    /// Must come from the same `VkSurfaceFormatKHR` as `format`; using the
    /// colour space of whichever format happened to be listed first is not a
    /// valid swapchain combination on many Linux drivers.
    color_space: vk::ColorSpaceKHR,
    extent: vk::Extent2D,
    images: Vec<vk::Image>,
    image_views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    render_pass: vk::RenderPass,
    pipeline: vk::Pipeline,
    pipeline_layout: vk::PipelineLayout,

    desc_layout: vk::DescriptorSetLayout,
    desc_pool: vk::DescriptorPool,
    atlas_set: vk::DescriptorSet,
    font_set: vk::DescriptorSet,
    sampler: vk::Sampler,
    atlas_tex: Texture,
    font_tex: Texture,

    cmd_pool: vk::CommandPool,
    cmd_buffers: Vec<vk::CommandBuffer>,
    vbufs: Vec<DynBuffer>,

    image_available: Vec<vk::Semaphore>,
    render_finished: Vec<vk::Semaphore>,
    fences: Vec<vk::Fence>,

    frame: usize,
    scratch: Vec<Vertex>,
    /// Optional one-shot screenshot support (used by the dev tooling).
    capture_path: Option<String>,
    capture_after: u32,
    frame_count: u32,
    capture_buf: Option<DynBuffer>,
}

impl Gfx {
    pub fn new(
        window: &winit::window::Window,
        atlas_px: &[u8],
        atlas_size: u32,
        font_px: &[u8],
        font_w: u32,
        font_h: u32,
    ) -> Result<Gfx, Box<dyn std::error::Error>> {
        unsafe {
            let entry = ash::Entry::load()?;

            let app_name = CStr::from_bytes_with_nul(b"catacomb-dos\0").unwrap();
            let app_info = vk::ApplicationInfo::default()
                .application_name(app_name)
                .application_version(vk::make_api_version(0, 1, 0, 0))
                .engine_name(app_name)
                .engine_version(vk::make_api_version(0, 1, 0, 0))
                .api_version(vk::make_api_version(0, 1, 2, 0));

            let mut exts =
                ash_window::enumerate_required_extensions(window.display_handle()?.as_raw())?
                    .to_vec();

            let mut layer_names: Vec<*const c_char> = Vec::new();
            let validation = std::env::var("CATACOMB_VALIDATION").is_ok();
            if validation {
                if entry
                    .enumerate_instance_layer_properties()?
                    .iter()
                    .any(|l| {
                        CStr::from_ptr(l.layer_name.as_ptr()).to_string_lossy()
                            == "VK_LAYER_KHRONOS_validation"
                    })
                {
                    layer_names.push(c"VK_LAYER_KHRONOS_validation".as_ptr());
                }
                // Debug utils is optional; asking for it on a driver that does
                // not advertise it makes instance creation fail outright.
                let has_debug_utils = entry
                    .enumerate_instance_extension_properties(None)?
                    .iter()
                    .any(|e| {
                        CStr::from_ptr(e.extension_name.as_ptr())
                            == ash::ext::debug_utils::NAME
                    });
                if has_debug_utils {
                    exts.push(ash::ext::debug_utils::NAME.as_ptr());
                }
            }

            let instance_info = vk::InstanceCreateInfo::default()
                .application_info(&app_info)
                .enabled_extension_names(&exts)
                .enabled_layer_names(&layer_names);
            let instance = entry.create_instance(&instance_info, None)?;

            let surface_loader = ash::khr::surface::Instance::new(&entry, &instance);
            let surface = ash_window::create_surface(
                &entry,
                &instance,
                window.display_handle()?.into(),
                window.window_handle()?.as_raw(),
                None,
            )?;

            // ---- pick a device -------------------------------------------
            let devices = instance.enumerate_physical_devices()?;
            if devices.is_empty() {
                return Err("no Vulkan device found".into());
            }
            // Prefer real GPUs, but keep a software (lavapipe/llvmpipe) device
            // as a fallback. Ubuntu systems running in a VM, over remote
            // desktop or without a driver installed often only expose a CPU
            // device; skipping it made the whole game fail to start there.
            let rank = |t: vk::PhysicalDeviceType| match t {
                vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                vk::PhysicalDeviceType::VIRTUAL_GPU => 1,
                vk::PhysicalDeviceType::CPU => 0,
                _ => 1,
            };
            let mut chosen: Option<(vk::PhysicalDevice, u32, u8)> = None;
            for pd in devices {
                let props = instance.get_physical_device_properties(pd);
                let device_rank = rank(props.device_type);
                // A lower-ranked device cannot replace an already chosen one.
                if chosen.is_some_and(|(_, _, best)| device_rank <= best) {
                    continue;
                }
                let qfps = instance.get_physical_device_queue_family_properties(pd);
                for (i, q) in qfps.iter().enumerate() {
                    let present = surface_loader
                        .get_physical_device_surface_support(pd, i as u32, surface)
                        .unwrap_or(false);
                    if q.queue_flags.contains(vk::QueueFlags::GRAPHICS) && present {
                        chosen = Some((pd, i as u32, device_rank));
                        break;
                    }
                }
            }
            let (physical, queue_family, _) =
                chosen.ok_or("no suitable graphics+present queue")?;

            let props = instance.get_physical_device_properties(physical);
            println!(
                "Vulkan device: {} ({:?})",
                CStr::from_ptr(props.device_name.as_ptr()).to_string_lossy(),
                props.device_type
            );

            let priorities = [1.0f32];
            let queue_infos = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(queue_family)
                .queue_priorities(&priorities)];
            let device_exts = [ash::khr::swapchain::NAME.as_ptr()];
            let device_info = vk::DeviceCreateInfo::default()
                .queue_create_infos(&queue_infos)
                .enabled_extension_names(&device_exts);
            let device = instance.create_device(physical, &device_info, None)?;
            let queue = device.get_device_queue(queue_family, 0);
            let swapchain_loader = ash::khr::swapchain::Device::new(&instance, &device);

            // ---- texture data --------------------------------------------
            // Keep the whole VkSurfaceFormatKHR pair. UNORM plus an sRGB
            // colour space passes our already sRGB-encoded EGA bytes through
            // unchanged; an SRGB *format* would encode them a second time and
            // wash the palette out on drivers that only advertise that form.
            let (format, color_space) = {
                let formats =
                    surface_loader.get_physical_device_surface_formats(physical, surface)?;
                let prefer = [
                    vk::Format::B8G8R8A8_UNORM,
                    vk::Format::R8G8B8A8_UNORM,
                    vk::Format::B8G8R8A8_SRGB,
                    vk::Format::R8G8B8A8_SRGB,
                ];
                let mut picked = formats[0];
                for p in prefer {
                    if let Some(f) = formats.iter().find(|f| f.format == p) {
                        picked = *f;
                        break;
                    }
                }
                (picked.format, picked.color_space)
            };
            if std::env::var_os("CATACOMB_DEBUG").is_some() {
                println!("swapchain format: {format:?}, color space: {color_space:?}");
            }

            let extent = {
                let caps =
                    surface_loader.get_physical_device_surface_capabilities(physical, surface)?;
                let size = window.inner_size();
                vk::Extent2D {
                    width: size
                        .width
                        .clamp(caps.min_image_extent.width, caps.max_image_extent.width)
                        .max(1),
                    height: size
                        .height
                        .clamp(caps.min_image_extent.height, caps.max_image_extent.height)
                        .max(1),
                }
            };

            let mut gfx = Gfx {
                _entry: entry,
                instance,
                surface_loader,
                surface,
                physical,
                device,
                swapchain_loader,
                queue,
                queue_family,
                swapchain: vk::SwapchainKHR::null(),
                format,
                color_space,
                extent,
                images: Vec::new(),
                image_views: Vec::new(),
                framebuffers: Vec::new(),
                render_pass: vk::RenderPass::null(),
                pipeline: vk::Pipeline::null(),
                pipeline_layout: vk::PipelineLayout::null(),
                desc_layout: vk::DescriptorSetLayout::null(),
                desc_pool: vk::DescriptorPool::null(),
                atlas_set: vk::DescriptorSet::null(),
                font_set: vk::DescriptorSet::null(),
                sampler: vk::Sampler::null(),
                atlas_tex: Texture {
                    image: vk::Image::null(),
                    view: vk::ImageView::null(),
                    memory: vk::DeviceMemory::null(),
                },
                font_tex: Texture {
                    image: vk::Image::null(),
                    view: vk::ImageView::null(),
                    memory: vk::DeviceMemory::null(),
                },
                cmd_pool: vk::CommandPool::null(),
                cmd_buffers: Vec::new(),
                vbufs: Vec::new(),
                image_available: Vec::new(),
                render_finished: Vec::new(),
                fences: Vec::new(),
                frame: 0,
                scratch: Vec::new(),
                capture_path: std::env::var("CATACOMB_SHOT").ok(),
                capture_after: std::env::var("CATACOMB_SHOT_FRAME")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(20),
                frame_count: 0,
                capture_buf: None,
            };

            gfx.create_render_pass();
            gfx.create_swapchain()?;
            gfx.create_commands();
            gfx.create_descriptors();
            // If the surface only offers SRGB swapchains, sample our sRGB
            // artwork through SRGB textures too so the hardware conversion is
            // applied exactly once (on sample and again on presentation).
            let srgb_textures = matches!(
                format,
                vk::Format::B8G8R8A8_SRGB | vk::Format::R8G8B8A8_SRGB
            );
            gfx.atlas_tex =
                gfx.upload_texture(atlas_px, atlas_size, atlas_size, srgb_textures)?;
            gfx.font_tex = gfx.upload_texture(font_px, font_w, font_h, srgb_textures)?;
            gfx.write_descriptors();
            gfx.create_pipeline();
            gfx.create_sync();
            Ok(gfx)
        }
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    // -- setup --------------------------------------------------------------

    unsafe fn create_render_pass(&mut self) {
        let attachment = vk::AttachmentDescription::default()
            .format(self.format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::PRESENT_SRC_KHR);
        let color_ref = [vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpass = vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&color_ref);
        let dep = vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
        let attachments = [attachment];
        let subpasses = [subpass];
        let deps = [dep];
        let info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses)
            .dependencies(&deps);
        self.render_pass = self
            .device
            .create_render_pass(&info, None)
            .expect("render pass");
    }

    unsafe fn create_swapchain(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let caps = self
            .surface_loader
            .get_physical_device_surface_capabilities(self.physical, self.surface)?;
        let present_modes = self
            .surface_loader
            .get_physical_device_surface_present_modes(self.physical, self.surface)?;

        let present_mode = if present_modes.contains(&vk::PresentModeKHR::MAILBOX) {
            vk::PresentModeKHR::MAILBOX
        } else {
            vk::PresentModeKHR::FIFO
        };

        // Drawing into an identity-transformed swapchain keeps the projection
        // and mouse mapping valid even on rotated displays. Requesting the
        // current transform instead would require rotating the vertices and
        // swapping the framebuffer extent.
        let pre_transform = if caps
            .supported_transforms
            .contains(vk::SurfaceTransformFlagsKHR::IDENTITY)
        {
            vk::SurfaceTransformFlagsKHR::IDENTITY
        } else {
            caps.current_transform
        };

        let mut extent = self.extent;
        // `current_extent` is expressed in the current transform's orientation;
        // when we deliberately request IDENTITY it can be the wrong way round.
        if caps.current_extent.width != u32::MAX
            && pre_transform == caps.current_transform
        {
            extent = caps.current_extent;
        }
        extent.width = extent
            .width
            .clamp(caps.min_image_extent.width, caps.max_image_extent.width)
            .max(1);
        extent.height = extent
            .height
            .clamp(caps.min_image_extent.height, caps.max_image_extent.height)
            .max(1);
        self.extent = extent;

        let mut count = caps.min_image_count + 1;
        if caps.max_image_count > 0 && count > caps.max_image_count {
            count = caps.max_image_count;
        }
        // The alpha field is a single flag, not a bitmask of every mode the
        // surface supports. Passing the whole mask is rejected by some drivers.
        let composite = if caps
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::OPAQUE)
        {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else if caps
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED)
        {
            vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED
        } else if caps
            .supported_composite_alpha
            .contains(vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED)
        {
            vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED
        } else {
            vk::CompositeAlphaFlagsKHR::INHERIT
        };
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface)
            .min_image_count(count)
            .image_format(self.format)
            .image_color_space(self.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(pre_transform)
            .composite_alpha(composite)
            .present_mode(present_mode)
            .clipped(true)
            .old_swapchain(self.swapchain);

        let new_swapchain = self.swapchain_loader.create_swapchain(&info, None)?;
        if self.swapchain != vk::SwapchainKHR::null() {
            self.swapchain_loader
                .destroy_swapchain(self.swapchain, None);
        }
        self.swapchain = new_swapchain;
        self.images = self.swapchain_loader.get_swapchain_images(self.swapchain)?;

        self.image_views.clear();
        for img in &self.images {
            let view_info = vk::ImageViewCreateInfo::default()
                .image(*img)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(self.format)
                .subresource_range(color_subresource());
            self.image_views
                .push(self.device.create_image_view(&view_info, None)?);
        }

        self.framebuffers.clear();
        for view in &self.image_views {
            let attachments = [*view];
            let fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(self.render_pass)
                .attachments(&attachments)
                .width(extent.width)
                .height(extent.height)
                .layers(1);
            self.framebuffers
                .push(self.device.create_framebuffer(&fb_info, None)?);
        }
        Ok(())
    }

    unsafe fn create_descriptors(&mut self) {
        let binding = vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT);
        let bindings = [binding];
        let layout_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        self.desc_layout = self
            .device
            .create_descriptor_set_layout(&layout_info, None)
            .unwrap();

        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(4)];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .pool_sizes(&sizes)
            .max_sets(4);
        self.desc_pool = self
            .device
            .create_descriptor_pool(&pool_info, None)
            .unwrap();

        let layouts = [self.desc_layout, self.desc_layout];
        let alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.desc_pool)
            .set_layouts(&layouts);
        let sets = self.device.allocate_descriptor_sets(&alloc).unwrap();
        self.atlas_set = sets[0];
        self.font_set = sets[1];

        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
        self.sampler = self.device.create_sampler(&sampler_info, None).unwrap();
    }

    unsafe fn write_descriptors(&mut self) {
        let atlas_info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(self.atlas_tex.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let font_info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(self.font_tex.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(self.atlas_set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&atlas_info),
            vk::WriteDescriptorSet::default()
                .dst_set(self.font_set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&font_info),
        ];
        self.device.update_descriptor_sets(&writes, &[]);
    }

    unsafe fn create_pipeline(&mut self) {
        let vert = read_spv(include_bytes!("../shaders/sprite.vert.spv"));
        let frag = read_spv(include_bytes!("../shaders/sprite.frag.spv"));
        let vert_mod = self
            .device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&vert), None)
            .unwrap();
        let frag_mod = self
            .device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&frag), None)
            .unwrap();

        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vert_mod)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(frag_mod)
                .name(c"main"),
        ];

        let bindings = [vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(std::mem::size_of::<Vertex>() as u32)
            .input_rate(vk::VertexInputRate::VERTEX)];
        let vis = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&ATTR_DESC);
        let ias = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = [vk::Viewport::default()
            .x(0.0)
            .y(0.0)
            .width(self.extent.width as f32)
            .height(self.extent.height as f32)
            .min_depth(0.0)
            .max_depth(1.0)];
        let scissor = [vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: self.extent,
        }];
        let vps = vk::PipelineViewportStateCreateInfo::default()
            .viewports(&viewport)
            .scissors(&scissor);
        let rs = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let ms = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_attach = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let cbs = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attach);
        let dynamic = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let ds = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic);

        let set_layouts = [self.desc_layout];
        let layout_info = vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts);
        self.pipeline_layout = self
            .device
            .create_pipeline_layout(&layout_info, None)
            .unwrap();

        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vis)
            .input_assembly_state(&ias)
            .viewport_state(&vps)
            .rasterization_state(&rs)
            .multisample_state(&ms)
            .color_blend_state(&cbs)
            .dynamic_state(&ds)
            .layout(self.pipeline_layout)
            .render_pass(self.render_pass)
            .subpass(0);
        let pipelines = self
            .device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
            .map_err(|(_, e)| e)
            .expect("graphics pipeline");
        self.pipeline = pipelines[0];

        self.device.destroy_shader_module(vert_mod, None);
        self.device.destroy_shader_module(frag_mod, None);
    }

    unsafe fn create_commands(&mut self) {
        let pool_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(self.queue_family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        self.cmd_pool = self.device.create_command_pool(&pool_info, None).unwrap();
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(MAX_FRAMES as u32);
        self.cmd_buffers = self.device.allocate_command_buffers(&alloc).unwrap();
    }

    unsafe fn create_sync(&mut self) {
        let sem = vk::SemaphoreCreateInfo::default();
        let fence = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        for _ in 0..MAX_FRAMES {
            self.image_available
                .push(self.device.create_semaphore(&sem, None).unwrap());
            self.render_finished
                .push(self.device.create_semaphore(&sem, None).unwrap());
            self.fences
                .push(self.device.create_fence(&fence, None).unwrap());
        }
    }

    // -- memory helpers -----------------------------------------------------

    /// Every `DynBuffer` created by `create_buffer` is persistently mapped.
    /// Vulkan requires memory to be unmapped before it is freed; drivers that
    /// enforce this crash at shutdown when the mapping is left open.
    unsafe fn destroy_dyn_buffer(&self, b: &DynBuffer) {
        self.device.unmap_memory(b.memory);
        self.device.destroy_buffer(b.buffer, None);
        self.device.free_memory(b.memory, None);
    }

    unsafe fn find_memory_type(&self, filter: u32, flags: vk::MemoryPropertyFlags) -> u32 {
        let props = self
            .instance
            .get_physical_device_memory_properties(self.physical);
        for i in 0..props.memory_type_count {
            if filter & (1 << i) != 0
                && props.memory_types[i as usize]
                    .property_flags
                    .contains(flags)
            {
                return i;
            }
        }
        panic!("no suitable memory type");
    }

    unsafe fn upload_texture(
        &self,
        pixels: &[u8],
        w: u32,
        h: u32,
        srgb: bool,
    ) -> Result<Texture, Box<dyn std::error::Error>> {
        let size = (w * h * 4) as vk::DeviceSize;
        let tex_format = if srgb {
            vk::Format::R8G8B8A8_SRGB
        } else {
            vk::Format::R8G8B8A8_UNORM
        };
        let staging = self.create_buffer(
            size,
            vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )?;
        // `create_buffer` already leaves the allocation persistently mapped.
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), staging.mapped, pixels.len());
        self.device.unmap_memory(staging.memory);

        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(tex_format)
            .extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = self.device.create_image(&image_info, None)?;
        let req = self.device.get_image_memory_requirements(image);
        let mem_type =
            self.find_memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL);
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(mem_type);
        let memory = self.device.allocate_memory(&alloc, None)?;
        self.device.bind_image_memory(image, memory, 0)?;

        self.one_shot(|cmd| {
            let range = color_subresource();
            let to_dst = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            let region = [vk::BufferImageCopy::default()
                .buffer_offset(0)
                .buffer_row_length(0)
                .buffer_image_height(0)
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                .image_extent(vk::Extent3D {
                    width: w,
                    height: h,
                    depth: 1,
                })];
            self.device.cmd_copy_buffer_to_image(
                cmd,
                staging.buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &region,
            );
            let to_shader = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_shader],
            );
        })?;

        self.device.destroy_buffer(staging.buffer, None);
        self.device.free_memory(staging.memory, None);

        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(tex_format)
            .subresource_range(color_subresource());
        let view = self.device.create_image_view(&view_info, None)?;
        Ok(Texture {
            image,
            view,
            memory,
        })
    }

    unsafe fn create_buffer(
        &self,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        mem_flags: vk::MemoryPropertyFlags,
    ) -> Result<DynBuffer, Box<dyn std::error::Error>> {
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = self.device.create_buffer(&info, None)?;
        let req = self.device.get_buffer_memory_requirements(buffer);
        let mem_type = self.find_memory_type(req.memory_type_bits, mem_flags);
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(mem_type);
        let memory = self.device.allocate_memory(&alloc, None)?;
        self.device.bind_buffer_memory(buffer, memory, 0)?;
        let mapped = self
            .device
            .map_memory(memory, 0, req.size, vk::MemoryMapFlags::empty())?
            as *mut u8;
        Ok(DynBuffer {
            buffer,
            memory,
            mapped,
            size: req.size as usize,
        })
    }

    unsafe fn one_shot<F: FnOnce(vk::CommandBuffer)>(
        &self,
        f: F,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.cmd_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cmd = self.device.allocate_command_buffers(&alloc)?[0];
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        self.device.begin_command_buffer(cmd, &begin)?;
        f(cmd);
        self.device.end_command_buffer(cmd)?;
        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        self.device
            .queue_submit(self.queue, &[submit], vk::Fence::null())?;
        self.device.queue_wait_idle(self.queue)?;
        self.device.free_command_buffers(self.cmd_pool, &cmds);
        Ok(())
    }

    // -- resize -------------------------------------------------------------

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.extent.width = w;
        self.extent.height = h;
        unsafe {
            let _ = self.device.device_wait_idle();
            self.recreate();
        }
    }

    unsafe fn recreate(&mut self) {
        for fb in &self.framebuffers {
            self.device.destroy_framebuffer(*fb, None);
        }
        self.framebuffers.clear();
        for v in &self.image_views {
            self.device.destroy_image_view(*v, None);
        }
        self.image_views.clear();
        if let Err(e) = self.create_swapchain() {
            eprintln!("swapchain recreation failed: {e}");
        }
    }

    // -- frame --------------------------------------------------------------

    pub fn draw(&mut self, atlas_quads: &[Vertex], font_quads: &[Vertex]) {
        let total = atlas_quads.len() + font_quads.len();
        if total == 0 {
            return;
        }
        unsafe {
            self.draw_inner(atlas_quads, font_quads);
        }
    }

    unsafe fn draw_inner(&mut self, atlas_quads: &[Vertex], font_quads: &[Vertex]) {
        self.frame_count = self.frame_count.wrapping_add(1);
        let fence = self.fences[self.frame];
        let _ = self.device.wait_for_fences(&[fence], true, u64::MAX);

        let acquired = self.swapchain_loader.acquire_next_image(
            self.swapchain,
            u64::MAX,
            self.image_available[self.frame],
            vk::Fence::null(),
        );
        let image_index = match acquired {
            Ok((idx, _)) => idx,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.recreate();
                return;
            }
            Err(e) => {
                eprintln!("acquire failed: {e:?}");
                return;
            }
        };

        self.device.reset_fences(&[fence]).unwrap();

        // Upload the transformed vertices. Scale the 640x400 layout to fill the
        // whole swapchain rather than letterboxing it: a borderless fullscreen
        // monitor is rarely 8:5, and the black bars read as a frame around the
        // game. Independent X/Y scale keeps every HUD edge on screen.
        let (w, h) = (self.extent.width as f32, self.extent.height as f32);
        let (sx, sy) = (w / VIRTUAL_W as f32, h / VIRTUAL_H as f32);
        self.scratch.clear();
        self.scratch.reserve(atlas_quads.len() + font_quads.len());
        let mut push = |v: &Vertex| {
            let x = v.pos[0] * sx;
            let y = v.pos[1] * sy;
            self.scratch.push(Vertex {
                pos: [x / w * 2.0 - 1.0, y / h * 2.0 - 1.0],
                uv: v.uv,
                color: v.color,
            });
        };
        for v in atlas_quads {
            push(v);
        }
        for v in font_quads {
            push(v);
        }

        let bytes = std::mem::size_of_val(self.scratch.as_slice());
        if self.vbufs.len() <= self.frame {
            self.vbufs.push(
                self.create_buffer(
                    bytes.max(1024) as vk::DeviceSize,
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                    vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                )
                .expect("vertex buffer"),
            );
        } else if self.vbufs[self.frame].size < bytes {
            self.destroy_dyn_buffer(&self.vbufs[self.frame]);
            self.vbufs[self.frame] = self
                .create_buffer(
                    (bytes * 2) as vk::DeviceSize,
                    vk::BufferUsageFlags::VERTEX_BUFFER,
                    vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                )
                .expect("vertex buffer");
        }
        std::ptr::copy_nonoverlapping(
            self.scratch.as_ptr() as *const u8,
            self.vbufs[self.frame].mapped,
            bytes,
        );

        let cmd = self.cmd_buffers[self.frame];
        self.device
            .reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
            .unwrap();
        let begin = vk::CommandBufferBeginInfo::default();
        self.device.begin_command_buffer(cmd, &begin).unwrap();

        let clear = [vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.0, 0.0, 0.0, 1.0],
            },
        }];
        let rp_begin = vk::RenderPassBeginInfo::default()
            .render_pass(self.render_pass)
            .framebuffer(self.framebuffers[image_index as usize])
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.extent,
            })
            .clear_values(&clear);
        self.device
            .cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);

        self.device.cmd_set_viewport(
            cmd,
            0,
            &[vk::Viewport::default()
                .x(0.0)
                .y(0.0)
                .width(w)
                .height(h)
                .min_depth(0.0)
                .max_depth(1.0)],
        );
        self.device.cmd_set_scissor(
            cmd,
            0,
            &[vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: self.extent,
            }],
        );

        self.device
            .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
        let vbuf = self.vbufs[self.frame].buffer;
        self.device.cmd_bind_vertex_buffers(cmd, 0, &[vbuf], &[0]);

        if !atlas_quads.is_empty() {
            self.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.atlas_set],
                &[],
            );
            self.device.cmd_draw(cmd, atlas_quads.len() as u32, 1, 0, 0);
        }
        if !font_quads.is_empty() {
            self.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.font_set],
                &[],
            );
            self.device
                .cmd_draw(cmd, font_quads.len() as u32, 1, atlas_quads.len() as u32, 0);
        }

        self.device.cmd_end_render_pass(cmd);
        // Optional readback: copy the finished image into a host buffer so the
        // dev tools can inspect a frame without relying on GDI capture.
        let capture = self.capture_path.is_some() && self.frame_count >= self.capture_after;
        if capture {
            let need = (self.extent.width * self.extent.height * 4) as vk::DeviceSize;
            let needs_new = match &self.capture_buf {
                Some(b) => (b.size as vk::DeviceSize) < need,
                None => true,
            };
            if needs_new {
                if let Some(old) = self.capture_buf.take() {
                    self.destroy_dyn_buffer(&old);
                }
                self.capture_buf = Some(
                    self.create_buffer(
                        need,
                        vk::BufferUsageFlags::TRANSFER_DST,
                        vk::MemoryPropertyFlags::HOST_VISIBLE
                            | vk::MemoryPropertyFlags::HOST_COHERENT,
                    )
                    .expect("capture buffer"),
                );
            }
            let cb = self.capture_buf.as_ref().unwrap();
            let img = self.images[image_index as usize];
            let to_src = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(img)
                .subresource_range(color_subresource())
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_src],
            );
            let region = [vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width: self.extent.width,
                    height: self.extent.height,
                    depth: 1,
                })];
            self.device.cmd_copy_image_to_buffer(
                cmd,
                img,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                cb.buffer,
                &region,
            );
            let to_present = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(img)
                .subresource_range(color_subresource())
                .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                .dst_access_mask(vk::AccessFlags::MEMORY_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_present],
            );
        }

        self.device.end_command_buffer(cmd).unwrap();

        let wait_sem = [self.image_available[self.frame]];
        let wait_stage = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let cmds = [cmd];
        let signal_sem = [self.render_finished[self.frame]];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&wait_sem)
            .wait_dst_stage_mask(&wait_stage)
            .command_buffers(&cmds)
            .signal_semaphores(&signal_sem);
        self.device
            .queue_submit(self.queue, &[submit], fence)
            .unwrap();

        let swapchains = [self.swapchain];
        let indices = [image_index];
        let present = vk::PresentInfoKHR::default()
            .wait_semaphores(&signal_sem)
            .swapchains(&swapchains)
            .image_indices(&indices);
        match self.swapchain_loader.queue_present(self.queue, &present) {
            Ok(false) => {}
            Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.recreate(),
            Err(e) => eprintln!("present failed: {e:?}"),
        }

        if capture {
            let _ = self.device.queue_wait_idle(self.queue);
            let path = self.capture_path.clone().unwrap();
            let bgra = matches!(
                self.format,
                vk::Format::B8G8R8A8_UNORM | vk::Format::B8G8R8A8_SRGB
            );
            let (w, h) = (self.extent.width, self.extent.height);
            let buf = self.capture_buf.as_ref().unwrap();
            let data = std::slice::from_raw_parts(buf.mapped, (w * h * 4) as usize);
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            for i in (0..data.len()).step_by(4) {
                let (r, g, b) = if bgra {
                    (data[i + 2], data[i + 1], data[i])
                } else {
                    (data[i], data[i + 1], data[i + 2])
                };
                rgb.push(r);
                rgb.push(g);
                rgb.push(b);
            }
            match write_ppm(&path, w, h, &rgb) {
                Ok(()) => eprintln!("captured {w}x{h} to {path}"),
                Err(e) => eprintln!("capture write failed: {e}"),
            }
            std::process::exit(0);
        }

        self.frame = (self.frame + 1) % MAX_FRAMES;
    }
}

fn color_subresource() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}

fn write_ppm(path: &str, w: u32, h: u32, rgb: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    write!(f, "P6\n{} {}\n255\n", w, h)?;
    f.write_all(rgb)?;
    f.flush()
}

fn read_spv(bytes: &[u8]) -> Vec<u32> {
    assert!(bytes.len() % 4 == 0);
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            for s in &self.image_available {
                self.device.destroy_semaphore(*s, None);
            }
            for s in &self.render_finished {
                self.device.destroy_semaphore(*s, None);
            }
            for f in &self.fences {
                self.device.destroy_fence(*f, None);
            }
            for b in &self.vbufs {
                self.destroy_dyn_buffer(b);
            }
            if let Some(b) = &self.capture_buf {
                self.destroy_dyn_buffer(b);
            }
            for fb in &self.framebuffers {
                self.device.destroy_framebuffer(*fb, None);
            }
            for v in &self.image_views {
                self.device.destroy_image_view(*v, None);
            }
            if self.swapchain != vk::SwapchainKHR::null() {
                self.swapchain_loader
                    .destroy_swapchain(self.swapchain, None);
            }
            for tex in [&self.atlas_tex, &self.font_tex] {
                if tex.view != vk::ImageView::null() {
                    self.device.destroy_image_view(tex.view, None);
                    self.device.destroy_image(tex.image, None);
                    self.device.free_memory(tex.memory, None);
                }
            }
            if self.sampler != vk::Sampler::null() {
                self.device.destroy_sampler(self.sampler, None);
            }
            if self.desc_pool != vk::DescriptorPool::null() {
                self.device.destroy_descriptor_pool(self.desc_pool, None);
            }
            if self.desc_layout != vk::DescriptorSetLayout::null() {
                self.device
                    .destroy_descriptor_set_layout(self.desc_layout, None);
            }
            if self.pipeline != vk::Pipeline::null() {
                self.device.destroy_pipeline(self.pipeline, None);
            }
            if self.pipeline_layout != vk::PipelineLayout::null() {
                self.device
                    .destroy_pipeline_layout(self.pipeline_layout, None);
            }
            if self.render_pass != vk::RenderPass::null() {
                self.device.destroy_render_pass(self.render_pass, None);
            }
            if self.cmd_pool != vk::CommandPool::null() {
                self.device.destroy_command_pool(self.cmd_pool, None);
            }
            self.device.destroy_device(None);
            self.surface_loader.destroy_surface(self.surface, None);
            self.instance.destroy_instance(None);
        }
    }
}
