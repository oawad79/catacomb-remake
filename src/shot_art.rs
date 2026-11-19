//! Original player-shot sprites from the shareware `CATACOMB.EXE` (EGA
//! `EGACHARS.CA2` data: small shot tiles 154..161, big shot tiles 448..479).
//!
//! Each frame is a grid of EGA palette indices (one hex digit per pixel);
//! `.` is transparent. Indexed `dir * 2 + stage`, dir N/E/S/W, stage 0/1.

pub const SMALL_SIZE: usize = 8;
pub const BIG_SIZE: usize = 16;

pub const SMALL_FRAMES: [&str; 8] = [
    "..ccce...ceeece4.eefcec4.efffee4.ceffec4..ceec4...ece4.....ec4..",
    "...ce4.....eee4...cfcc4..ecffc4..effce4...ece4.......c..........",
    "...........cece...cefececeeffcececefffec4ecefeec.44ceec4...4444.",
    "...........ee.....ccee..cefffc..efffce..4ecce4c..4444...........",
    "...ec4....ece4....cefc4..ceefec4.efffee4.effcec4.ceeece4..ccce4.",
    "...ec4....eee4....cfec4...cffce4..ecfee4...ece4...c444..........",
    ".........ecec...eceeec..cecffeeccffffececeffece44ceec44..4444...",
    "...........ee.....eecc....cfffec..effcee.c4ecce4...4444.........",
];

pub const BIG_FRAMES: [&str; 8] = [
    ".......................c4...........bfecc4..........efffec4........befffcec4.......bfffefcc4.......beffffcc4.......eefffcec4........efffcec4........eeffec4.........beffcf4..........eeffc4...........eefc4............effc4...........beefc4............eec4...",
    ".....................bbc44..........becccc4........bffffce4........effffccc4.......ffffffce4.......ffffffce4.......feffefce4.......ffefece44........fefcec4.........eeeecc4..........ecec4...........eec4...........fece4..........feec4...........eece4........",
    "................................................ef.....ffffeb...eef..effeffffb..ceeeeeeefffffeb.eccecefffffffcb.44eceeceeffffcc...44ccecfffccc4.....4cceccccec4......444eeec44..........4444....................................................................",
    "........................................................................................eeec.........cceccccec......ccecfffccc....eceeceeffffcc.eccecefffffffcb4ceeeeeeefffffeb4eef44effeffffb4.ef4....ffffeb4..44.....444444...................................",
    ".........ecee4...........ceef4..........ecef4...........cee4...........cece4..........cceeee4.........cecfef4.........ecefeff4.......ecfeffef4.......ecffffff4.......ecffffff4.......cccffffe4........ecffffb4........cccceb4...........cbb4....................",
    "...eece4...........feec4............fece4............eec4............ecec4..........eeeecc..........fefcec4........ffefece4........feffefce4.......ffffffce4.......ffffffce4.......effffccc4.......bffffce4.........becccc4..........bbc4.......................",
    "...................................................beffff.....fe..bffffeffe..fee.befffffeeeeeeec.bcfffffffececce.ccffffeeceece44..cccfffcecc44....ceccccecc4.......4ceee444..........444........................................................................",
    "....................................................................................ceee..........ceccccecc.......cccfffcecc.....ccffffeeceece...bcfffffffececce.befffffeeeeeeec.4bffffeffe44fee..4beffff44..4fe...444444.....44................................",
];
