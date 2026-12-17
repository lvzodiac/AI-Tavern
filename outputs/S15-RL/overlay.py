from pathlib import Path
import json,re,time,subprocess,threading,queue,sys,os
from collections import defaultdict
from live_state import Recruit, label, number
ROOT=Path(__file__).resolve().parent
LOG=Path('D:/Hearthstone/Logs')
AUDIT=ROOT/'local-training'/'human-review'
ENT=re.compile(r'\[entityName=(.*?) id=(\d+) zone=(\w+) zonePos=(\d+) cardId=(\w*) player=(\d+)\]')
TAG=re.compile(r'tag=(\w+) value=(-?\w+)')
class Brain:
 def __init__(self):
  path=ROOT/'models/growth-b3752.json'
  exe='score_live.exe'
  self.proc=subprocess.Popen([str(ROOT/exe),str(path)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,creationflags=subprocess.CREATE_NO_WINDOW,encoding='utf8')
  init=json.loads(self.proc.stdout.readline())
  self.batch=init['batch'];self.meta=init['cards']
  self.gods={str(v['dbf']):k for k,v in self.meta.items() if k.startswith('BGFYM_')}
 def score(self,**data):
  self.proc.stdin.write(json.dumps(data)+'\n');self.proc.stdin.flush()
  return json.loads(self.proc.stdout.readline())
 def close(self):
  self.proc.stdin.close();self.proc.wait(timeout=3)


class Parser:
 def __init__(self):
  self.route=None;self.plan_note=None
  self.active=set();self.ids={};self.global_tags={};self.bob=None;self.tier=1
  self.life_turn=0;self.prev_life=0;self.lost=False;self.snapshot=None;self.choice_scores=[]
  self.opponents=[];self.fight_turn=None;self.recycle=None;self.previous_target=None
  self.tags=defaultdict(dict);self.owner=None;self.turn=0;self.clear();self.step='';self.action_callback=None
  self.ent=None;self.resources=defaultdict(dict);self.player=None;self.bg=False
 def clear(self):
  self.source='';self.options=[];self.choice=[];self.mode='';self.last=None
 def update_tag(self,e,key,v):
  self.tags[e][key]=v
  if key.startswith('BACON_GLOBAL_OLD_GOD_'):self.global_tags[key]=v
  if key=='ZONE':
   if v in ('HAND','PLAY'):self.active.add(e)
   else:self.active.discard(e)
 def opponent(self):
  if not self.bob or self.fight_turn==self.turn:return
  self.fight_turn=self.turn
  cards=[]
  for e in self.active:
   t=self.tags[e]
   if t.get('ZONE')!='PLAY' or t.get('CARDTYPE')!='MINION' or t.get('CONTROLLER')!=self.bob or not self.ids.get(e):continue
   pos=number(t,'ZONE_POSITION',0)
   if pos>0:cards.append(dict(eid=e,id=self.ids[e],pos=pos,zone='opponent',atk=number(t,'ATK'),hp=number(t,'HEALTH'),buffs=[k for k in ('DIVINE_SHIELD','WINDFURY','TAUNT','REBORN','VENOMOUS') if t.get(k)=='1']))
  if 1<=len(cards)<=7:
   self.opponents=(self.opponents+[sorted(cards,key=lambda a:a['pos'])])[-3:]
 def feed(self,l):
  if 'GameState.' not in l:return
  kind,_,l=l.partition('() - ');l=l.strip()
  if kind.endswith('DebugPrintPower') and l.startswith('BLOCK_START BlockType=ATTACK') and self.turn%2==0:
   self.opponent()
  if kind.endswith('DebugPrintPower') and l.startswith('BLOCK_START BlockType=PLAY'):
   m=ENT.search(l)
   if m:
    name,eid,zone,pos,cid,player=m.groups()
    if self.owner and player==self.owner:
     target_match=ENT.search(l.partition('Target=')[2])
     target=target_match[1] if target_match and target_match[5] else ''
     action=None
     if zone=='HAND':action='play_card'
     elif self.tags[int(eid)].get('CARDTYPE')=='HERO_POWER':action='hero_power'
     elif zone=='PLAY' and int(pos) and (self.tags[int(eid)].get('HAS_ACTIVATE_POWER')=='1' or self.tags[int(eid)].get('INTERACTABLE_OBJECT')=='1'):action='activate'
     elif 'DragBuy' in cid:action='buy'
     elif 'DragSell' in cid:action='sell'
     elif 'Reroll' in cid:action='refresh'
     elif 'TechUp' in cid:action='upgrade'
     elif 'LockAll' in cid:action='freeze'

     if action=='hero_power':
      self.previous_target=int(target_match[2]) if target_match else None
     if action and self.action_callback:
      self.action_callback(action,name,target,cid,int(eid),int(target_match[2]) if target_match else None)
     if self.recycle and action:self.recycle=None
     if self.route and action=='play_card' and self.route['cycle'] and self.route['steps'][0]==['play_card',int(eid)]:
      self.recycle=(int(eid),cid)
     if self.route:
      subject=int(target_match[2]) if target_match and action in ('buy','sell') else int(eid)
      if self.route['steps'][0]==[action,subject] and len(self.route['steps'])>1:
       self.route['steps'].pop(0)
      else:self.route=None
     if action:self.clear()
   return
  if kind.endswith('DebugPrintPower'):
   if l.startswith('CREATE_GAME'):
    callback=self.action_callback;self.__init__();self.action_callback=callback;return
   if l.startswith(('FULL_ENTITY','SHOW_ENTITY','CHANGE_ENTITY','Player EntityID')):
    m=re.search(r'(?:\bID=|Entity=| id=)(\d+)',l)
    self.ent=int(m[1]) if m else None
    if self.ent and (card:=re.search(r'CardID=(\w+)',l)):self.ids[self.ent]=card[1]
    return
   if l.startswith('tag=BACON_GLOBAL_OLD_GOD_') and (m:=TAG.match(l)):
    self.global_tags[m[1]]=m[2]
   if l.startswith('tag=') and self.ent:
    if m:=TAG.match(l):self.update_tag(self.ent,m[1],m[2])
   if l.startswith('TAG_CHANGE Entity=') and (m:=TAG.search(l)):
    key,v=m.groups();who=l[18:m.start()].strip()
    if who=='GameEntity':
     if key=='TURN':self.turn=int(v);self.route=None;self.recycle=None;self.previous_target=None
     if key=='STEP':
      self.step=v
      if v!='MAIN_ACTION':self.clear();self.route=None
     if key=='STATE' and v=='COMPLETE':self.clear();self.step='FINAL_GAMEOVER'
    elif who.isdigit():self.update_tag(int(who),key,v)
    elif z:=re.search(r' id=(\d+)',who):self.update_tag(int(z[1]),key,v)
    elif key in ('RESOURCES','RESOURCES_USED','TEMP_RESOURCES','TURN','PLAYER_TECH_LEVEL','CURRENT_PLAYER','BACON_OLD_GOD_ATTACK','BACON_OLD_GOD_HEALTH') and v.isdigit():
     self.resources[who][key]=int(v)
     if key=='TURN' and self.turn%2:self.player=who
     if key=='RESOURCES' and self.turn==1 and self.step=='MAIN_START':self.player=who
  elif kind.endswith(('SendOption','SendChoices','SendChoice')):
   if 'm_chosenEntities[' in l and (m:=ENT.search(l)) and self.action_callback:
    self.action_callback('choice',m[1],'',m[5],int(m[2]),None)
   self.clear()
  elif kind.endswith(('DebugPrintOptions','DebugPrintEntityChoices')):
   if l.startswith('id='):
    self.clear();self.mode='choice' if 'ChoiceType=' in l else 'normal'
    self.mull='MULLIGAN' in l
    if self.mode=='choice':self.route=None
    return
   if l.startswith('option '):self.last=None
   m=ENT.search(l)
   if not m:return
   name,eid,z,pos,cid,p=m.groups()
   if not cid:return
   self.ids.setdefault(int(eid),cid)
   if l.startswith('Source='):
    self.source=cid
    return
   if l.startswith(('option ','target ')) and p==self.owner:
    tags=self.tags[int(eid)]
    if z=='HAND' and tags.get('ZONE')=='PLAY':
     z='PLAY'
     pos=tags.get('ZONE_POSITION','0')
    elif z=='HAND' and tags.get('ZONE') in ('GRAVEYARD','SETASIDE','REMOVEDFROMGAME','DECK'):
     return
    elif z in ('PLAY','HAND') and tags.get('ZONE')==z and int(tags.get('ZONE_POSITION','0'))>0:
     pos=tags['ZONE_POSITION']
   item=dict(short='error=REQ_ENOUGH_MANA ' in l,attack='REQ_ATTACKER_CAN_ATTACK' in l,targeted=False,name=name,eid=int(eid),zone=z,pos=int(pos),id=cid,p=p,ok=' error=NONE' in l,cap=' error=REQ_MINION_CAP ' in l,targets=[])
   if l.startswith('Entities['):self.choice.append(item)
   elif l.startswith('option '):
    self.options.append(item);self.last=item
    if 'BaconShop' in cid and 'Reroll' in cid:self.owner=p;self.bg=True
   elif l.startswith('target ') and self.last:
    self.last['targeted']=True
    if item['ok']:self.last['targets'].append(item)
 def advise(self,brain):
  self.expected_ids=None;self.plan_note=None;self.snapshot=None;self.choice_scores=[];self.trial=None
  if self.step.startswith('FINAL'):return '对局结束','等待下一局',''
  if self.mode=='choice' and self.choice:
   self.route=None
   if self.mull:
    heroes=[a for a in self.choice if 'HERO' in a['id'].upper() and self.tags[a['eid']].get('ARMOR','').isdigit()]
    if len(heroes)==len(self.choice):
     pick=max(heroes,key=lambda a:int(self.tags[a['eid']]['ARMOR']))
     return '英雄参考 · '+pick['name'],'按初始护甲保血，技能搭配需手判','开局'
    return '选英雄 · 请手选','等待完整护甲信息',''
   if not self.bg:return '等待酒馆对局','',''
   return Recruit(self,brain).discovery(brain)
  if not self.options or not self.owner or self.step!='MAIN_ACTION':
   return ('战斗中' if self.bg and self.turn and self.turn%2==0 else '等待招募信息'),'请在炉石中操作',''
  state=Recruit(self,brain)
  own=self.owner;items=state.items;buttons=state.buttons;legal=state.legal
  if 'roll' not in buttons:return '等待商店更新','特殊阶段请手选',''
  board,hand,shop=state.board,state.hand,state.shop
  allowed,sellable=state.buy,state.sell
  gold,tier,turn,status=state.gold,state.tier,state.turn,state.status
  def tag(a,key,default):return number(self.tags[a['eid']],key,default)
  if not 1<=tier<=7 or len(board)>7 or not self.turn%2 or state.incomplete:
   self.route=None
   return '正在同步','等下一次商店更新',status
  ready=state.known_gold and (turn>=5 or bool(state.skills) or len(board)==7)
  self.snapshot.update(plan=ready,opponents=self.opponents)
  out=brain.score(**self.snapshot)
  if not out:
   self.route=None
   return '正在同步','局面暂时无法评分，请手选',status
  scores={v[0]:v for v in out['scores']}
  self.trial=out.get('route')
  if self.trial:
   status+=f" · {len(self.trial['trials'])} 路试算"
   trials=[v for v in self.trial['trials'] if isinstance(v,dict)]
   if trials and not self.route:
    chosen=max(trials,key=lambda v:v['score'])
    immediate=max(trials,key=lambda v:v['now']-v['risk']+0.25*max(-2,min(2,v['learned'])))
    self.trial['without_next']=immediate['first']
    if chosen['first']!=immediate['first'] and chosen['now']<immediate['now'] and chosen['next']>immediate['next']:
     self.trial['invest']=True
  for e,v in scores.items():v[1]+=state.bonus(items[e])[0]
  def power(a):return scores[a['eid']][1]
  def target(a):
   choices=[t for t in a['targets'] if t['ok'] and t['eid'] in scores and t['zone']=='PLAY' and t['pos']]
   if choices:
    if a['id']=='BG28_897':
     choices=[t for t in choices if t['p']==own] or choices
    best_target=max(choices,key=power)
    return '指向 '+('场上 ' if best_target['p']==own else '商店 ')+label(best_target)
   if not a['targets']:return '按牌面效果使用'
   return '日志未给出可评分目标，请手选'
  def planned(route):
   if not route or not ready:return
   steps=route['steps']
   op,e=steps[0]
   a=items.get(e)
   if op in ('activate','hero_power'):return state.use(route)
   if op in ('upgrade','refresh'):
    if op=='upgrade' and legal('up'):return f'升到 {tier+1} 本','多步比较 · 升本',status
    if op=='refresh' and legal('roll') and shop:return '刷新商店','多步比较 · 刷新后重算',status
    return
   if not a or e not in scores:return
   if any(items.get(i,{}).get('id')!=route['ids'].get(i) for _,i in steps):return
   if op=='buy':
    if len(board)==7 and len(steps)==1 and not scores[e][4]:return
    if e not in allowed or a['zone']!='shop' or len(hand)>=10:return
    if any(i not in sellable for k,i in steps if k=='sell' and i!=e):return
   elif op=='sell':
    if e not in sellable or a['zone']!='board' or a['id'].endswith('_G'):return
    if len(steps)>1:
     replacement=items[steps[1][1]]
     if steps[1][0]=='buy':
      if replacement['zone']!='shop' or len(hand)>=10 or not route.get('funded') or replacement['eid'] not in state.fundable:return
     elif len(board)!=7 or replacement['zone']!='hand' or replacement['eid'] not in scores or not (replacement['ok'] or replacement.get('cap')):return
    elif not route['cycle']:return
   elif op=='play_card':
    if a['zone']!='hand' or not a['ok'] or len(board)>=7:return
   else:return
   self.expected_ids=(op,e)
   kind='经济循环' if route['cycle'] else '换怪' if route['swap'] else '多步比较'
   verbs={'buy':'买入','sell':'卖出','play_card':'打出'}
   if route.get('funded') and op=='sell':kind=f"卖后预计 {route['funded']} 金"
   note=kind+' · '+target(a) if op=='play_card' else kind
   if len(steps)>1:
    k,i=steps[1];note+=' · 预计再'+verbs[k]+items[i]['name']
   elif route['cycle']:note+=' · 回收刚打出的随从'
   return verbs[op]+'　'+label(a),note,status
  if self.route and self.route.get('funded') and self.route['steps'][0][0]=='sell' and (not self.trial or self.trial['steps']!=self.route['steps']):
   self.route=None
  if self.route:
   answer=planned(self.route)
   if answer:
    self.plan_note=self.route['steps'].copy()
    return answer
   self.route=None
  # Recheck the exact new body after a discovery, including whether it is still worth cycling.
  if self.recycle and len(board)==7:
   eid,cid=self.recycle
   old=items.get(eid)
   if old and old['id']==cid and old['zone']=='board' and eid in sellable and eid in scores and not cid.endswith('_G'):
    replacements=[c for c in hand if c['cap'] and c['eid'] in scores]
    best=max(replacements,key=power,default=None)
    if best and power(best)>power(old):
     self.route=dict(steps=[['sell',eid],['play_card',best['eid']]],ids={eid:cid,best['eid']:best['id']},cycle=False,swap=True)
     answer=planned(self.route)
     if answer:self.plan_note=self.route['steps'].copy();return answer
     self.route=None
  route=out.get('route')
  if route:
   route['ids']={i:items[i]['id'] for _,i in route['steps'] if i in items}
   answer=planned(route)
   if answer:
    self.plan_note=route['steps'].copy()
    if len(route['steps'])>1:self.route=route
    if route.get('invest'):return answer[0],answer[1],answer[2]+' · 侧重下回合'
    return answer
  for a in sorted(hand,key=lambda v:(v['eid'] not in scores,v['pos'])):
   if a['id']=='BG28_897' and not board:continue
   if a['ok'] and (len(board)<7 or a['eid'] not in scores):
    return '打出　'+label(a),'规则 · '+target(a),status
  buys=[a for a in shop if a['eid'] in allowed and a['eid'] in scores]
  best=max(buys,key=power,default=None)
  if len(board)==7 and best and not scores[best['eid']][4]:
   weak=min((a for a in board if a['eid'] in scores and a['eid'] in sellable),key=power,default=None)
   if not (weak and power(best)>power(weak)+0.38):best=None
  if legal('up') and (not best or out['up']>=power(best)):
   return f'升到 {tier+1} 本','模型 · 按盒子升本键',status
  if best and len(board)==7 and not scores[best['eid']][4]:best=None
  if best:return '买入　'+label(best),'模型 · 商店从左数，悬停后按购买键',status
  spell=next((a for a in shop if a['eid'] in allowed and self.tags[a['eid']].get('CARDTYPE') in ('SPELL','BATTLEGROUND_SPELL')),None)
  if spell:return '买入　'+label(spell),'规则 · 酒馆法术',status
  if state.skills and not (out.get('route') or {}).get('tested'):
   source,targets,cost,kind=next(iter(state.skills.values()))
   return '可用 · '+source['name'],f'{cost} 金 · 未能模拟，请手判目标和收益',status
  if legal('roll') and not shop:return '等待商店更新','未识别商店，暂不建议刷新',status
  if legal('roll'):return '刷新商店','规则 · 先检查对子和技能',status
  if len(board)>1:
   lineup=sorted(board,key=lambda a:a['pos'])
   def opener(c):
    return (tag(c,'WINDFURY',0),tag(c,'DIVINE_SHIELD',0),c['atk'] or 0)
   if not any(tag(c,k,0) for c in lineup for k in ('DEATHRATTLE','AVENGE','ADJACENT_BUFF')):
    first=max(lineup,key=opener)
    if first!=lineup[0] and any(opener(first)[:2]):
     return '站位参考 · '+label(first)+' 移到最左','优先风怒或圣盾先攻，检查相邻效果和冻结',status
  return '检查站位与冻结','暂时没有明确建议',status

def matches(suggestion,action,name,target,eid,target_id):
 ids=suggestion.get('expected_ids')
 if ids:
  if action in ('activate','hero_power'):
   return suggestion['text'].startswith('发动 ' if action=='activate' else '技能 ') and tuple(ids)==(eid,target_id)
  return tuple(ids)==(action,target_id if action in ('buy','sell') else eid)
 verb={'buy':'买入','sell':'卖出','refresh':'刷新','upgrade':'升到','freeze':'冻结','play_card':'打出'}.get(action)
 subject=target if action in ('buy','sell') else name
 return bool(verb and suggestion['text'].startswith(verb) and (action in ('refresh','upgrade') or (subject and subject in suggestion['text'])))

def follow(post,stop):
 b=None
 try:
  b=Brain()
  AUDIT.mkdir(parents=True,exist_ok=True)
  audit_path=AUDIT/f'game-{time.strftime("%Y%m%d-%H%M%S")}.jsonl'
  last_advice=None; last_suggestion=None
  def write_audit(row):
   with audit_path.open('a',encoding='utf8') as handle:handle.write(json.dumps(row,ensure_ascii=False)+'\n')
  def show(a):
   nonlocal last_advice,last_suggestion
   post((b.batch,*a))
   advice=(a[0],a[1],a[2],getattr(p,'expected_ids',None))
   if a[0].startswith(('等待','正在同步','战斗中','对局结束','等新对局')):
    if a[0].startswith(('等待','正在同步')) and last_suggestion and p and last_suggestion['turn']==p.turn:return
    last_advice=last_suggestion=None
    return
   if advice!=last_advice and not any(x in a[0] for x in ('等待','正在同步','战斗中','读取暂停','日志更新')):
    last_suggestion={'type':'suggestion','time':time.strftime('%Y-%m-%dT%H:%M:%S'),'batch':b.batch,'turn':p.turn if p else None,'text':a[0],'reason':a[1],'status':a[2]}
    last_suggestion['expected_ids']=p.expected_ids
    last_suggestion['route']=p.plan_note
    last_suggestion.update(snapshot=p.snapshot,choice_scores=p.choice_scores,trial=p.trial)
    write_audit(last_suggestion);last_advice=advice
  def record_action(action,name,target,cid,eid,target_id):
   nonlocal last_advice,last_suggestion
   row={'type':'observed_action','time':time.strftime('%Y-%m-%dT%H:%M:%S'),'turn':p.turn if p else None,'action':action,'card':name,'target':target,'card_id':cid}
   row.update(eid=eid,target_id=target_id)
   if last_suggestion and last_suggestion['turn']==p.turn:
    row['suggestion']=last_suggestion['text']
    row['matches_latest_suggestion']=matches(last_suggestion,action,name,target,eid,target_id)
   last_suggestion=last_advice=None
   write_audit(row)
  p=None
  file=None;offset=0;partial=b'';last=0;check=0;pending=False;stale=False
  show(('等待炉石日志','打开单人酒馆战棋后自动识别','本机模型已就绪'))
  while not stop.is_set():
   if time.monotonic()>=check:
    check=time.monotonic()+1
    files=list(LOG.glob('*/Power.log'))
    newest=max(files,key=lambda v:v.stat().st_mtime,default=None)
    if newest!=file or (file and file.stat().st_size<offset):
     file=newest;offset=0;partial=b'';p=Parser();pending=False
     history_end=file.stat().st_size if file else 0
     last_advice=last_suggestion=None
     show(('正在同步' if file else '等待日志','读取本地 Power.log',''))
   if not file:stop.wait(.4);continue
   with file.open('rb') as handle:
    handle.seek(offset);chunk=handle.read(2**21);offset=handle.tell()
   if chunk:
    parts=(partial+chunk).split(b'\n');partial=parts.pop()
    cursor=offset-len(partial)
    cursor-=sum(len(line)+1 for line in parts)
    for line in parts:
     cursor+=len(line)+1
     p.action_callback=record_action if cursor>history_end else None
     if b'GameState.' in line:p.feed(line.decode('utf8','replace'))
    last=file.stat().st_mtime;pending=True;stale=False
    if len(chunk)==2**21:continue
   if time.time()-last>65:
    if not stale:show(('等新对局 / 日志更新','超过 65 秒没有新记录，已隐藏旧建议','等待招募'));stale=True
   elif pending:
    show(p.advise(b));pending=False
   stop.wait(.19)
 except Exception as e:
  post(('—','读取暂停',type(e).__name__+' · 请重启助手','没有发出游戏操作'))
 finally:
  if b:b.close()

def window():
 import tkinter as tk
 import ctypes
 ctypes.windll.user32.SetProcessDPIAware()
 root=tk.Tk();root.title('酒馆助手 · 本地建议');root.overrideredirect(True)
 root.attributes('-topmost',True);root.attributes('-alpha',.96)
 root.geometry('+26+160');root.configure(bg='#42605c')
 frame=tk.Frame(root,bg='#101d26',padx=15,pady=11);frame.pack(padx=1,pady=1)
 frame.columnconfigure(0,minsize=295)
 def txt(row,col,text,size,color,bold=False):
  w=tk.Label(frame,text=text,bg='#101d26',fg=color,font=('Microsoft YaHei UI',size,'bold' if bold else 'normal'),anchor='w',justify='left',wraplength=340)
  w.grid(row=row,column=col,sticky='w',columnspan=1 if row==0 else 3,pady=2)
  return w
 title=txt(0,0,'●  酒馆助手   /   本地连接中',10,'#66dec2',True)
 fold=txt(0,1,'收起',10,'#b4c5d2');close=txt(0,2,'  ×',13,'#e5eeee')
 action=txt(1,0,'正在载入模型',16,'#fff0b9',True)
 note=txt(2,0,'读取已通过复测的存档',10,'#daebf2')
 info=txt(3,0,'',9,'#93acbb')
 def drag(e):root.dx=e.x_root-root.winfo_x();root.dy=e.y_root-root.winfo_y()
 def move(e):root.geometry(f'+{max(0,min(root.winfo_screenwidth()-100,e.x_root-root.dx))}+{max(0,min(root.winfo_screenheight()-40,e.y_root-root.dy))}')
 for w in [title,action,note,info,frame]:
  w.bind('<Button-1>',drag);w.bind('<B1-Motion>',move);w.configure(cursor='fleur')
 def toggle(e):
  hidden=fold['text']=='收起'
  for w in (note,info):w.grid_remove() if hidden else w.grid()
  fold.configure(text='展开' if hidden else '收起')
 stop=threading.Event();q=queue.SimpleQueue()
 def end(*_):stop.set();root.destroy()
 fold.bind('<Button-1>',toggle);close.bind('<Button-1>',end)
 for w in [fold,close]:w.configure(cursor='hand2')
 root.protocol('WM_DELETE_WINDOW',end)
 def update():
  while not q.empty():
   batch,a,n,i=q.get();title.configure(text=f'●  酒馆助手    /    本地  {batch} · 跨回合')
   action.configure(text=a);note.configure(text=n);info.configure(text=i)
  root.after(100,update)
 worker=threading.Thread(target=follow,args=(q.put,stop),daemon=True);worker.start()
 update()
 if '--check' in sys.argv:root.after(2200,end)
 root.mainloop();worker.join(1)
if __name__=='__main__':window()

