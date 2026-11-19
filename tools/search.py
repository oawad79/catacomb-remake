import urllib.request, urllib.parse, re, ssl, sys

ctx = ssl._create_unverified_context()
q = urllib.parse.quote(' '.join(sys.argv[1:]))
urls = [
    'https://lite.duckduckgo.com/lite/?q=' + q,
    'https://search.marginalia.nu/search?query=' + q,
]
for base in urls:
    try:
        req = urllib.request.Request(base, headers={'User-Agent': 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36'})
        h = urllib.request.urlopen(req, timeout=30, context=ctx).read().decode('utf-8', 'ignore')
        print('URL', base, len(h))
        for m in re.finditer(r'<a[^>]+href="(https?://[^"]+)"[^>]*>(.*?)</a>', h):
            u = m.group(1)
            if 'duckduckgo.com' in u:
                continue
            print(u)
            print(re.sub('<.*?>', '', m.group(2)))
    except Exception as e:
        print('ERR', base, e)
