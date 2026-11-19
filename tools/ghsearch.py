import urllib.request, urllib.parse, json, ssl, sys

ctx = ssl._create_unverified_context()
def get(u):
    req = urllib.request.Request(u, headers={'User-Agent': 'Mozilla/5.0'})
    return urllib.request.urlopen(req, timeout=30, context=ctx).read()

q = ' '.join(sys.argv[1:])
if len(sys.argv) > 1 and sys.argv[1] == '--code':
    q = ' '.join(sys.argv[2:])
    d = json.loads(get('https://grep.app/api/search?q=' + urllib.parse.quote(q)))
    print(json.dumps(d, indent=1)[:20000])
else:
    d = json.loads(get('https://api.github.com/search/repositories?q=' + urllib.parse.quote(q)))
    for it in d.get('items', [])[:30]:
        print(it['full_name'], '|', it.get('language'), '|', (it.get('description') or '')[:120])
