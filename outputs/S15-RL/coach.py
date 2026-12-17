from pathlib import Path
import json,re,time,subprocess,threading,queue,sys,os
from collections import defaultdict
ROOT=Path(__file__).resolve().parent
LOG=Path('D:/Hearthstone/Logs')
ENT=re.compile(r'\[entityName=(.*?) id=(\d+) zone=(\w+) zonePos=(\d+) cardId=(\w*) player=(\d+)\]')
TAG=re.compile(r'tag=(\w+) value=(-?\w+)')
class Brain:
 def __init__(self):
  path=Path(json.loads((ROOT/'local-training/current.json').read_text(encoding='utf8'))['model'])
  self.proc=subprocess.Popen([str(ROOT/'score.exe'),str(path)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,creationflags=subprocess.CREATE_NO_WINDOW,encoding='utf8')
  self.batch=json.loads(self.proc.stdout.readline())['batch']
 def score(self,**data):
  self.proc.stdin.write(json.dumps(data)+'\n');self.proc.stdin.flush()
  return json.loads(self.proc.stdout.readline())
 def close(self):
  self.proc.stdin.close();self.proc.wait(timeout=3)
class Parser:
 def __init__(self):
  self.tags=defaultdict(dict);self.owner=None;self.turn=0;self.clear();self.step=''
  self.ent=None;self.resources=defaultdict(dict);self.player=None;self.bg=False
 def clear(self):
  self.options=[];self.choice=[];self.mode='';self.last=None
 def feed(self,l):
  if 'GameState.' not in l:return
  kind,_,l=l.partition('() - ');l=l.strip()
  if kind.endswith('DebugPrintPower'):
   if l.startswith('CREATE_GAME'):self.__init__();return
   if l.startswith(('FULL_ENTITY','SHOW_ENTITY','CHANGE_ENTITY','Player EntityID')):
    m=re.search(r'(?:ID=| id=)(\d+)',l)
    self.ent=int(m[1]) if m else None
    return
   if l.startswith('tag=') and self.ent:
    if m:=TAG.match(l):self.tags[self.ent][m[1]]=m[2]
   if l.startswith('TAG_CHANGE Entity=') and (m:=TAG.search(l)):
    key,v=m.groups();who=l[18:m.start()].strip()
    if who=='GameEntity':
     if key=='TURN':self.turn=int(v)
     if key=='STEP':
      self.step=v
      if v!='MAIN_ACTION':self.clear()
     if key=='STATE' and v=='COMPLETE':self.clear();self.step='FINAL_GAMEOVER'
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
   item=dict(name=name,eid=int(eid),zone=z,pos=int(pos),id=cid,p=p,ok=' error=NONE' in l,targets=[])
   if l.startswith('Entities['):self.choice.append(item)
   elif l.startswith('option '):
    self.options.append(item);self.last=item
    if 'BaconShop' in cid and 'Reroll' in cid:self.owner=p;self.bg=True
   elif l.startswith('target ') and self.last and item['ok']:self.last['targets'].append(item)
 def advise(self,brain):
  if self.step.startswith('FINAL'):return '对局结束','等待下一局',''
  if self.mode=='choice' and self.choice:
   if self.mull:return '选英雄 · 请手选','选择后自动跟进招募',''
   if not self.bg:return '等待酒馆对局','',''
   cards=[dict(c,zone='choice',atk=None,hp=None) for c in self.choice]
   out=brain.score(turn=max(1,(self.turn+1)//2),tier=1,gold=0,price=0,life=30,cards=cards)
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
  out=brain.score(turn=turn,tier=tier,gold=max(0,gold),price=max(0,price),life=life,cards=cards)
  scores={v[0]:v for v in out['scores']}
  def label(a):return f"{a['pos']} 号 {a['name']}"
  def power(a):return scores[a['eid']][1]
  def target(a):
   choices=[t for t in a['targets'] if t['eid'] in scores and t['p']==own and t['zone']=='PLAY' and t['pos']]
   return '目标 · '+label(max(choices,key=power)) if choices else '有目标时请手选'
  for a in hand:
   if a['ok'] and (len(board)<7 or a['eid'] not in scores):
    return '打出　'+label(a),'规则 · '+target(a),status
  buys=[a for a in shop if a['ok'] and a['eid'] in scores]
  best=max(buys,key=power,default=None)
  if len(board)==7 and best and not scores[best['eid']][4]:
   sellable={v['eid'] for v in buttons.get('sell',{}).get('targets',[])}
   weak=min((a for a in board if a['eid'] in scores and a['eid'] in sellable),key=power,default=None)
   if weak and power(best)>power(weak)+0.38 and (not legal('up') or power(best)>out['up']):
    return '卖出　'+label(weak),'模型 · 为 '+best['name']+' 腾位置，卖后重算',status
   best=None
  if legal('up') and (not best or out['up']>=power(best)):
   return f'升到 {tier+1} 本','模型 · 按盒子升本键',status
  if best:return '买入　'+label(best),'模型 · 商店从左数，悬停后按购买键',status
  spell=next((a for a in shop if a['ok'] and self.tags[a['eid']].get('CARDTYPE')=='SPELL'),None)
  if spell:return '买入　'+label(spell),'规则 · 酒馆法术',status
  if legal('skill'):return '技能　'+buttons['skill']['name'],'规则 · '+target(buttons['skill']),status
  if legal('roll'):return '刷新商店','规则 · 先检查对子和技能',status
  return '检查站位与冻结','暂时没有明确建议',status

