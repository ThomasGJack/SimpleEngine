"""Essai de la boîte noire sur un PC réel. Lancer depuis la racine du clone, après
cargo build --release -p client -p editor. Écrit tout dans le dossier donné en argument ; un
second argument choisit un autre projet que le lac (ses modèles doivent être présents)."""
import json,sys,time,subprocess,os,random,urllib.request,shutil
OUT=os.path.abspath(sys.argv[1]); os.makedirs(OUT,exist_ok=True)
EXE='.exe' if os.name=='nt' else ''
SOURCE=sys.argv[2] if len(sys.argv)>2 else 'demos/lac-de-montagne'
PROJ=os.path.join(OUT,os.path.basename(os.path.normpath(SOURCE))); CFG=os.path.join(OUT,'mcp.toml')
if not os.path.exists(PROJ): shutil.copytree(SOURCE,PROJ)
open(CFG,'w').write('version = 1\nenabled = true\nport = 7941\n\n[[clients]]\nname = "essai"\ntoken = "essai-local-boite-noire-228"\npermissions = ["read", "scenes", "scripts", "run"]\n')
class Mcp:
    def __init__(s):
        s.sid=None; s.n=0
        s.rpc('initialize',{'protocolVersion':'2025-06-18','capabilities':{},'clientInfo':{'name':'essai','version':'1'}})
        s.rpc('notifications/initialized',None,True)
    def rpc(s,m,p,note=False):
        s.n+=1; b={'jsonrpc':'2.0','method':m}
        if p is not None: b['params']=p
        if not note: b['id']=s.n
        h={'Content-Type':'application/json','Accept':'application/json, text/event-stream','Authorization':'Bearer essai-local-boite-noire-228'}
        if s.sid: h['Mcp-Session-Id']=s.sid
        op=urllib.request.build_opener(urllib.request.ProxyHandler({}))
        r=op.open(urllib.request.Request('http://127.0.0.1:7941/mcp',json.dumps(b).encode(),h),timeout=120)
        s.sid=r.headers.get('Mcp-Session-Id',s.sid); t=r.read().decode()
        if note: return
        for l in t.splitlines():
            if l.startswith('data:') and '"id"' in l: t=l[5:]
        d=json.loads(t); return d.get('result',d)
    def call(s,tool,**a):
        r=s.rpc('tools/call',{'name':tool,'arguments':a})
        for x in r.get('content',[]):
            if x.get('type')=='text':
                try: return json.loads(x['text'])
                except Exception: return x['text']
        return r
def link():
    for _ in range(240):
        try: return Mcp()
        except Exception as e: err=e; time.sleep(0.5)
    raise err
def save(name,v): json.dump(v,open(os.path.join(OUT,name),'w',encoding='utf-8'),ensure_ascii=False,indent=1)
def card():
    """Fréquence de la mémoire de la carte (MHz) : elle baisse seule, ce qui fausse la comparaison."""
    try: return float(subprocess.run(['nvidia-smi','--query-gpu=clocks.mem','--format=csv,noheader,nounits'],capture_output=True,text=True,timeout=5).stdout.split()[0])
    except Exception: return None
res={}
# 1. Jeu seul, sans synchronisation verticale : blocs alternés avec et sans enregistrement.
p=subprocess.Popen([os.path.abspath('target/release/client'+EXE),'--project',PROJ,'--mcp','--mcp-config',CFG,'--no-vsync','--window-size','1920x1080','--seconds','210'],stdout=open(os.path.join(OUT,'client.log'),'w'),stderr=subprocess.STDOUT)
m=link(); time.sleep(25)
blocks=[]; random.seed(228)
for _ in range(14):
    pair=[True,False]; random.shuffle(pair)
    for on in pair:
        m.call('performance_record',on=on); time.sleep(1)
        before=card(); m.call('profile_start'); time.sleep(3); g=m.call('get_profile'); after=card(); m.call('profile_stop')
        if not blocks: save('profil.json',g)
        blocks.append({'on':on,'mhz':[before,after],'profile':g})
res['blocs']=blocks
m.call('performance_record',on=True); time.sleep(12)
for t,a in [('performance_report',{}),('performance_memory',{'programs':True}),('get_hardware',{}),('performance_timeline',{})]: save('jeu_'+t+'.json',m.call(t,recording='live',**a) if t!='get_hardware' else m.call(t))
p.terminate(); p.wait(); time.sleep(3)
# 2. Éditeur : partie dans l'éditeur, panneau Profileur détaché, image de l'écran à prendre pendant la pause.
p=subprocess.Popen([os.path.abspath('target/release/editor'+EXE),'--project',PROJ,'--mcp-config',CFG,'--detach','Profileur','--seconds','150'],stdout=open(os.path.join(OUT,'editeur.log'),'w'),stderr=subprocess.STDOUT)
m=link(); time.sleep(20); m.call('run'); time.sleep(30)
for t,a in [('performance_report',{}),('performance_memory',{}),('performance_timeline',{})]: save('editeur_'+t+'.json',m.call(t,**a))
print('CAPTURE : 20 s pour prendre une image des deux fenêtres',flush=True); time.sleep(20)
p.terminate(); p.wait()
save('blocs.json',res); print('fini')
