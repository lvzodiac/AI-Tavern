from pathlib import Path
import json,re,time,subprocess,threading,queue,sys,os
from collections import defaultdict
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
  self.batch=json.loads(self.proc.stdout.readline())['batch']
 def score(self,**data):
  self.proc.stdin.write(json.dumps(data)+'\n');self.proc.stdin.flush()
  return json.loads(self.proc.stdout.readline())
 def close(self):
  self.proc.stdin.close();self.proc.wait(timeout=3)
FUSION='BG37_Giant_911'
ADVENTURER='BG37_035'

class Parser:
 def __init__(self):
  self.route=None;self.plan_note=None
  self.tags=defaultdict(dict);self.owner=None;self.turn=0;self.clear();self.step='';self.action_callback=None
  self.ent=None;self.resources=defaultdict(dict);self.player=None;self.bg=False
 def clear(self):
  self.source='';self.options=[];self.choice=[];self.mode='';self.last=None
 def feed(self,l):
  if 'GameState.' not in l:return
  kind,_,l=l.partition('() - ');l=l.strip()
  if kind.endswith('DebugPrintPower') and l.startswith('BLOCK_START BlockType=PLAY'):
   m=ENT.search(l)
   if m:
    name,eid,zone,pos,cid,player=m.groups()
    if self.owner and player==self.owner:
     target_match=ENT.search(l.partition('Target=')[2])
     target=target_match[1] if target_match else ''
     action=None
     if zone=='HAND':action='play_card'
     elif zone=='PLAY' and int(pos) and cid in (FUSION,ADVENTURER):action='activate'
     elif 'DragBuy' in cid:action='buy'
     elif 'DragSell' in cid:action='sell'
     elif 'Reroll' in cid:action='refresh'
     elif 'TechUp' in cid:action='upgrade'
     elif 'LockAll' in cid:action='freeze'
     elif 'HERO' in cid.upper() and cid.lower().endswith('p'):action='hero_power'
     if action and self.action_callback:
      self.action_callback(action,name,target,cid,int(eid),int(target_match[2]) if target_match else None)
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
    return
   if l.startswith('tag=') and self.ent:
    if m:=TAG.match(l):self.tags[self.ent][m[1]]=m[2]
   if l.startswith('TAG_CHANGE Entity=') and (m:=TAG.search(l)):
    key,v=m.groups();who=l[18:m.start()].strip()
    if who=='GameEntity':
     if key=='TURN':self.turn=int(v);self.route=None
     if key=='STEP':
      self.step=v
      if v!='MAIN_ACTION':self.clear();self.route=None
     if key=='STATE' and v=='COMPLETE':self.clear();self.step='FINAL_GAMEOVER'
    elif who.isdigit():self.tags[int(who)][key]=v
    elif z:=re.search(r' id=(\d+)',who):self.tags[int(z[1])][key]=v
    elif key in ('RESOURCES','RESOURCES_USED','TEMP_RESOURCES','TURN','PLAYER_TECH_LEVEL','CURRENT_PLAYER') and v.isdigit():
     self.resources[who][key]=int(v)
     if key=='TURN' and self.turn%2:self.player=who
     if key=='RESOURCES' and self.turn==1 and self.step=='MAIN_START':self.player=who
  elif kind.endswith(('SendOption','SendChoices','SendChoice')):self.clear()
  elif kind.endswith(('DebugPrintOptions','DebugPrintEntityChoices')):
   if l.startswith('id='):
    self.clear();self.mode='choice' if 'ChoiceType=' in l else 'normal'
    self.mull='MULLIGAN' in l
    return
   if l.startswith('option '):self.last=None
   m=ENT.search(l)
   if not m:return
   name,eid,z,pos,cid,p=m.groups()
   if not cid:return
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
   item=dict(name=name,eid=int(eid),zone=z,pos=int(pos),id=cid,p=p,ok=' error=NONE' in l,cap=' error=REQ_MINION_CAP ' in l,targets=[])
   if l.startswith('Entities['):self.choice.append(item)
   elif l.startswith('option '):
    self.options.append(item);self.last=item
    if 'BaconShop' in cid and 'Reroll' in cid:self.owner=p;self.bg=True
   elif l.startswith('target ') and self.last and item['ok']:self.last['targets'].append(item)
 def advise(self,brain):
  self.expected_ids=None;self.plan_note=None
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
   cards=[dict(c,zone='choice',atk=None,hp=None) for c in self.choice]
   out=brain.score(turn=max(1,(self.turn+1)//2),tier=1,gold=0,price=0,life=30,cards=cards)
   if self.source=='BG34_BlackMarket':
    res=self.resources.get(self.player,{})
    budget=res.get('RESOURCES',0)-res.get('RESOURCES_USED',0)
    available=[c for c in cards if int(self.tags[c['eid']].get('COST','999'))<=budget]
    scores={v[0]:v[1] for v in out['scores']} if out else {}
    candidates=[c for c in available if c['eid'] in scores or c['id']==FUSION]
    if candidates:
     pick=max(candidates,key=lambda c:(c['id']==FUSION,scores.get(c['eid'],0)))
     reason='规则 · 优先同族发现' if pick['id']==FUSION else '模型 · 仅比较可负担随从'
     return '时空扭曲 · '+pick['name'],reason,f'剩余 {budget} 枚 · 未评估法术组合'
    if len(available)==1:return '时空扭曲 · '+available[0]['name'],'仅此项费用符合',''
    return '时空扭曲 · 请手选','可选项缺少随从评分',''
   if out and len(out['scores'])==len(cards):
    pick=max(out['scores'],key=lambda v:v[1])[0]
    return '选　'+next(c['name'] for c in cards if c['eid']==pick),'模型参考 · 仅比较随从单卡','发现'
   return '特殊选择 · 请手选','选完自动跟进',''
  if not self.options or not self.owner or self.step!='MAIN_ACTION':
   return ('战斗中' if self.bg and self.turn and self.turn%2==0 else '等待招募信息'),'请在炉石中操作',''
  own=self.owner;buttons={};items={};hero=None
  for a in self.options:
   cid=a['id']
   if a['p']==own and a['pos']==0:
    if 'Reroll' in cid:buttons['roll']=a
    if 'TechUp' in cid:buttons['up']=a
    if 'LockAll' in cid:buttons['freeze']=a
    if 'DragSell' in cid:buttons['sell']=a
    if 'HERO' in cid.upper() and 'ATTACK' not in cid:
     if self.tags[a['eid']].get('CARDTYPE')=='HERO':hero=a
     elif a['ok'] and cid.lower().endswith('p'):buttons['skill']=a
   if not a['pos'] or a['zone'] not in ('PLAY','HAND'):continue
   zone=('board' if a['zone']=='PLAY' else 'hand') if a['p']==own else 'shop'
   if zone=='shop' and a['zone']!='PLAY':continue
   if a['eid'] in items:continue
   t=self.tags[a['eid']]
   def val(k):return int(t[k]) if t.get(k,'').isdigit() else None
   items[a['eid']]=dict(a,zone=zone,atk=val('ATK'),hp=val('HEALTH'))
  for v in buttons.get('sell',{}).get('targets',[]):
   if v['p']==own and v['zone']=='PLAY' and v['pos']:
    t=self.tags[v['eid']]
    items[v['eid']]=dict(v,zone='board',atk=int(t['ATK']) if t.get('ATK','').isdigit() else None,hp=int(t['HEALTH']) if t.get('HEALTH','').isdigit() else None)
  if 'roll' not in buttons:return '等待商店更新','特殊阶段请手选',''
  def legal(k):return k in buttons and buttons[k]['ok']
  def tag(a,key,default):
   v=self.tags[a['eid']].get(key) if a else None
   return int(v) if v and v.isdigit() else default
  turn=(self.turn+1)//2
  res=self.resources.get(self.player,{})
  gold=res.get('RESOURCES',0)-res.get('RESOURCES_USED',0)+res.get('TEMP_RESOURCES',0)
  up=buttons.get('up');u=re.search('TechUp0?([2-7])',up['id']) if up else None
  tier=int(u[1])-1 if u else res.get('PLAYER_TECH_LEVEL',6)
  price=tag(up,'COST',gold)
  life=tag(hero,'HEALTH',30)-tag(hero,'DAMAGE',0)+tag(hero,'ARMOR',0)
  cards=list(items.values())
  board,hand,shop=([a for a in cards if a['zone']==zone] for zone in ('board','hand','shop'))
  status=f'第 {turn} 回合    ·    {tier} 本    ·    场上 {len(board)}    ·    手牌 {len(hand)}'
  if not 1<=tier<=7 or len(board)>7 or not turn or not self.turn%2:return '正在同步','等下一次商店更新',''
  if any('Giant_' in a['id'] or 'PreMadeChamp' in a['id'] for a in shop):return '时空扭曲 · 请手选','特殊商店暂不报价',status
  # Legal targets are listed in Power.log as option targets, even when they are
  # absent from the ordinary board/shop options. Include them in scoring.
  present={a['eid'] for a in cards}
  for option in self.options:
   for t in option['targets']:
    if t['eid'] in present or t['zone']!='PLAY' or not t['pos']:continue
    tags=self.tags[t['eid']]
    def target_stat(key):return int(tags[key]) if tags.get(key,'').isdigit() else None
    tzone='board' if t['p']==own else 'shop'
    cards.append(dict(t,zone=tzone,atk=target_stat('ATK'),hp=target_stat('HEALTH')))
    present.add(t['eid'])
  allowed={v['eid'] for a in self.options if a['ok'] and 'DragBuy' in a['id'] for v in a['targets']}
  sellable={v['eid'] for a in self.options if a['ok'] and 'DragSell' in a['id'] for v in a['targets']}
  for c in cards:c['buffs']=[k for k in ('DIVINE_SHIELD','WINDFURY','REBORN','VENOMOUS') if tag(c,k,0)]
  ready=turn>=5 and len(cards)==len(items) and 'RESOURCES' in res and bool(board) and gold>=0
  out=brain.score(turn=turn,tier=tier,gold=max(0,gold),price=max(0,price),life=life,cards=cards,plan=ready)
  if not out:
   self.route=None
   return '正在同步','局面暂时无法评分，请手选',status
  scores={v[0]:v for v in out['scores']}
  def label(a):return f"{a['pos']} 号 {a['name']}"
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
   if op in ('upgrade','refresh'):
    if op=='upgrade' and legal('up'):return f'升到 {tier+1} 本','多步比较 · 升本',status
    if op=='refresh' and legal('roll'):return '刷新商店','多步比较 · 刷新后重算',status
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
     if len(board)!=7 or replacement['zone']!='hand' or replacement['eid'] not in scores:return
     if not (replacement['ok'] or replacement.get('cap')):return
    elif not route['cycle']:return
   elif op=='play_card':
    if a['zone']!='hand' or not a['ok'] or len(board)>=7:return
   else:return
   self.expected_ids=(op,e)
   kind='经济循环' if route['cycle'] else '换怪' if route['swap'] else '多步比较'
   verbs={'buy':'买入','sell':'卖出','play_card':'打出'}
   note=kind+' · '+target(a) if op=='play_card' else kind
   if len(steps)>1:
    k,i=steps[1];note+=' · 预计再'+verbs[k]+items[i]['name']
   elif route['cycle']:note+=' · 回收刚打出的随从'
   return verbs[op]+'　'+label(a),note,status
  if self.route:
   answer=planned(self.route)
   if answer:
    self.plan_note=self.route['steps'].copy()
    return answer
   self.route=None
  # A minion can have separate move, activate and attack options with the same eid.
  for cid in (FUSION,ADVENTURER):
   for source in self.options:
    if source['id']!=cid or source['p']!=own or source['zone']!='PLAY' or not source['pos'] or not source['ok']:continue
    if tag(source,'INTERACTABLE_OBJECT',0)!=1:continue
    cost=tag(source,'INTERACTABLE_OBJECT_COST',1)
    if cost>gold or (cid==FUSION and len(hand)>=10):continue
    legal_ids={t['eid'] for t in source['targets'] if t['p']==own and t['zone']=='PLAY' and t['pos']}
    choices=[c for c in board if c['eid'] in legal_ids and c['eid']!=source['eid']]
    if not choices:continue
    def priority(c):
     race=self.tags[c['eid']].get('CARDRACE')
     peers=sum(self.tags[b['eid']].get('CARDRACE')==race for b in board) if race and race!='ALL' else 0
     return (peers if cid==FUSION else 0,scores.get(c['eid'],[0,-999])[1])
    chosen=max(choices,key=priority)
    self.expected_ids=(source['eid'],chosen['eid'])
    effect='同族发现' if cid==FUSION else '鲜血宝石'
    return '发动 '+label(source)+' → 场上 '+label(chosen),f'规则 · {cost} 金 · {effect}',status
  route=out.get('route')
  if route:
   route['ids']={i:items[i]['id'] for _,i in route['steps'] if i in items}
   answer=planned(route)
   if answer:
    self.plan_note=route['steps'].copy()
    if len(route['steps'])>1:self.route=route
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
  if legal('skill'):return '技能　'+buttons['skill']['name'],'规则 · '+target(buttons['skill']),status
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
   advice=(a[0],a[1],a[2])
   if a[0].startswith(('等待','正在同步','战斗中','对局结束','等新对局')):
    last_advice=last_suggestion=None
    return
   if advice!=last_advice and not any(x in a[0] for x in ('等待','正在同步','战斗中','读取暂停','日志更新')):
    last_suggestion={'type':'suggestion','time':time.strftime('%Y-%m-%dT%H:%M:%S'),'batch':b.batch,'turn':p.turn if p else None,'text':a[0],'reason':a[1],'status':a[2]}
    last_suggestion['expected_ids']=p.expected_ids
    last_suggestion['route']=p.plan_note
    write_audit(last_suggestion);last_advice=advice
  def record_action(action,name,target,cid,eid,target_id):
   nonlocal last_advice,last_suggestion
   row={'type':'observed_action','time':time.strftime('%Y-%m-%dT%H:%M:%S'),'turn':p.turn if p else None,'action':action,'card':name,'target':target,'card_id':cid}
   row.update(eid=eid,target_id=target_id)
   if last_suggestion and last_suggestion['turn']==p.turn:
    row['suggestion']=last_suggestion['text']
    expected={'activate':'发动','buy':'买入','sell':'卖出','refresh':'刷新','upgrade':'升到','freeze':'冻结','play_card':'打出','hero_power':'技能'}.get(action)
    subject=target if action in ('buy','sell') else name
    text=last_suggestion['text']
    row['matches_latest_suggestion']=bool(expected and text.startswith(expected) and
      (action in ('refresh','upgrade') or (subject and subject in text)) and
      (action!='activate' or last_suggestion['expected_ids']==(eid,target_id)) and
      (not last_suggestion['route'] or action in ('refresh','upgrade') or last_suggestion['expected_ids']==(action,target_id if action in ('buy','sell') else eid)))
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
   batch,a,n,i=q.get();title.configure(text=f'●  酒馆助手    /    本地  {batch} · 连续决策')
   action.configure(text=a);note.configure(text=n);info.configure(text=i)
  root.after(100,update)
 worker=threading.Thread(target=follow,args=(q.put,stop),daemon=True);worker.start()
 update()
 if '--check' in sys.argv:root.after(2200,end)
 root.mainloop();worker.join(1)
if __name__=='__main__':window()

