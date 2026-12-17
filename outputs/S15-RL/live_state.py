"""Read-only recruit snapshots. Power options grant permission; tags supply visibility."""
import re
from collections import defaultdict

def number(tags, key, default=None):
    val = tags.get(key)
    return int(val) if val is not None and str(val).lstrip('-').isdigit() else default

def label(a):
    return f"{a['pos']} 号 {a['name']}"

def usable_activate(tags, group):
    # Move and attack may have the exact same entity ID as the extra button.
    if tags.get('INTERACTABLE_OBJECT') != '1' or tags.get('HAS_ACTIVATE_POWER') == '0':
        return None
    buttons = [a for a in group if a['zone']=='PLAY' and a['pos'] and not a.get('attack')]
    targeted = [a for a in buttons if a.get('targeted')]
    if len(targeted)==1:
        act = targeted[0]
    elif len(buttons)==2:
        # Both move and activate must be legal for an ambiguous untargeted pair.
        if not all(x['ok'] for x in buttons):
            return None
        act = buttons[-1]
    else:
        return None
    if act['ok'] and (not act.get('targeted') or act['targets']):
        return act

class Recruit:
    def __init__(self, parser, brain):
        self.p, self.meta = p, meta = parser, brain.meta
        self.turn = max(1,(p.turn+1)//2)
        res = p.resources.get(p.player,{})
        self.gold = res.get('RESOURCES',0)-res.get('RESOURCES_USED',0)+res.get('TEMP_RESOURCES',0)
        self.known_gold = 'RESOURCES' in res and self.gold>=0
        self.groups = defaultdict(list)
        self.buttons = {}
        self.buy, self.sell = set(),set()
        for a in p.options:
            self.groups[a['eid']].append(a)
            if a['p']!=p.owner or a['pos']:continue
            for part,key in [('TechUp','up'),('Reroll','roll'),('LockAll','freeze')]:
                if part in a['id']:self.buttons[key]=a
            if not a['ok']:continue
            if 'DragBuy' in a['id']:
                self.buy.update(t['eid'] for t in a['targets'] if t['p']!=p.owner)
            if 'DragSell' in a['id']:
                self.sell.update(t['eid'] for t in a['targets'] if t['p']==p.owner)
        up = self.buttons.get('up')
        match = re.search('TechUp0?([2-7])',up['id']) if up else None
        self.tier = int(match[1])-1 if match else res.get('PLAYER_TECH_LEVEL',p.tier)
        p.tier = self.tier
        self.price = number(p.tags[up['eid']],'COST',self.gold) if up else 99
        self.items,self.skills,self.acts,self.powers = {},{},[],[]
        self.hero = None
        self.life,self.armor = 30,0
        self.incomplete = False
        self.deity = None
        god = brain.gods.get(p.global_tags.get('BACON_GLOBAL_OLD_GOD_DBID'))
        req = number(p.global_tags,'BACON_GLOBAL_OLD_GOD_SUMMON_REQ')
        if god and req:
            self.deity=dict(id=god,threshold=req,atk=res.get('BACON_OLD_GOD_ATTACK',1) or 1,
                            hp=res.get('BACON_OLD_GOD_HEALTH',1) or 1)
        visible = set()
        for a in p.options:
            for t in [a,*a['targets']]:
                if t['pos'] and t['zone'] in ('HAND','PLAY'):
                    visible.add(t['eid'])
                    if t['p']!=p.owner and t['zone']=='PLAY':p.bob=t['p']
        excluded = {a['eid'] for a in p.choice}
        # No player names, game identifiers or face-down cards enter the snapshot.
        for eid in sorted(p.active|visible):
            if eid in excluded:continue
            tags = p.tags[eid]
            raw = self.groups[eid][0] if self.groups[eid] else {}
            owner = tags.get('CONTROLLER',raw.get('p'))
            z = tags.get('ZONE',raw.get('zone'))
            if z not in ('PLAY','HAND'):continue
            kind = tags.get('CARDTYPE')
            own = owner==p.owner
            if not own and (not p.bob or owner!=p.bob or z!='PLAY'):continue
            cid = p.ids.get(eid) or raw.get('id','')
            info = meta.get(cid,{})
            if own and z=='PLAY' and kind=='HERO':
                self.hero=cid.split('_SKIN')[0]
                self.armor=number(tags,'ARMOR',0)
                self.life=number(tags,'HEALTH',30)-number(tags,'DAMAGE',0)+self.armor
                continue
            if own and z=='PLAY' and kind=='HERO_POWER':
                self.ability(eid,cid,info,tags,False)
                continue
            if kind not in ('MINION','BATTLEGROUND_SPELL','SPELL') and not (not kind and eid in visible):continue
            if z=='PLAY' and kind=='SPELL' and own:continue
            pos=number(tags,'ZONE_POSITION',raw.get('pos',0))
            if pos<=0:continue
            if not cid:
                self.incomplete=True
                continue
            zone = 'shop' if not own else 'hand' if z=='HAND' else 'board'
            # A just-played card can still be named in an obsolete hand option.
            live=next((a for a in self.groups[eid] if a['zone']==z and a['ok']),raw)
            c=dict(id=cid,eid=eid,zone=zone,pos=pos,name=info.get('name') or raw.get('name') or cid,
                   p=owner,ok=bool(live.get('ok') and live.get('zone')==z),cap=bool(live.get('cap')),
                   targets=live.get('targets',[]),atk=number(tags,'ATK'),hp=number(tags,'HEALTH'),
                   buffs=[k for k in ('DIVINE_SHIELD','WINDFURY','REBORN','VENOMOUS','TAUNT') if tags.get(k)=='1'])
            if zone=='shop':
                c['cost']=number(tags,'BACON_OVERRIDE_BG_COST') or (number(tags,'COST') if kind!='MINION' else None)
            if zone=='hand':c['locked']=not (c['ok'] or c['cap'])
            if zone=='board' and (tags.get('HAS_ACTIVATE_POWER')=='1' or info.get('act') is not None):
                self.ability(eid,cid,info,tags,True)
            self.items[eid]=c
        self.board,self.hand,self.shop = (sorted([c for c in self.items.values() if c['zone']==z],key=lambda a:a['pos']) for z in ('board','hand','shop'))
        for zone in (self.board,self.hand,self.shop):
            if [a['pos'] for a in zone]!=list(range(1,len(zone)+1)):self.incomplete=True
        short=sum(a.get('short',False) and 'DragBuy' in a['id'] and 'Spell' not in a['id'] for a in p.options)
        unpaid=[c['eid'] for c in self.shop if c['eid'] not in self.buy and meta.get(c['id'],{}).get('kind')=='Minion']
        self.fundable=unpaid if short==len(unpaid) else []
        self.aberrations=sum(bool(meta.get(c['id'],{}).get('race',0)&512) for c in self.board)
        self.status=f'第 {self.turn} 回合 · {self.tier} 本 · {self.gold} 金 · 场上 {len(self.board)} · 手牌 {len(self.hand)}'
        if self.deity:
            self.status+=f"\n{meta[god]['name']} · 场上畸变怪 {self.aberrations} · 唤醒需阵亡 {req}"
        if p.life_turn!=self.turn and self.hero and p.source!='BG34_BlackMarket':
            p.lost=p.life_turn==self.turn-1 and self.life<p.prev_life
            p.life_turn=self.turn
        if self.hero and p.life_turn==self.turn:p.prev_life=self.life
        self.snapshot=dict(turn=self.turn,tier=self.tier,gold=max(0,self.gold),price=max(0,self.price),
            life=self.life,armor=self.armor,hero=self.hero,powers=self.powers,acts=self.acts,
            deity=self.deity,previous_target=p.previous_target,opponents=p.opponents,fundable=self.fundable,source=p.source,lost=p.lost,buy=sorted(self.buy),sell=sorted(self.sell),
            upgrade=self.legal('up'),roll=self.legal('roll'),cards=[self.compact(c) for c in self.items.values()])
        p.snapshot=self.snapshot

    @staticmethod
    def compact(c):
        return {k:v for k,v in c.items() if k in ('eid','id','zone','pos','atk','hp','buffs','cost','locked')}

    def legal(self,key):
        return self.buttons.get(key,{}).get('ok',False)

    def ability(self,eid,cid,info,tags,act):
        group=self.groups[eid]
        if act:
            button=usable_activate(tags,group)
            cost=number(tags,'INTERACTABLE_OBJECT_COST',info.get('act'))
        else:
            button=next((x for x in group if x['ok'] and not x['pos'] and (not x.get('targeted') or x['targets'])),None)
            cost=number(tags,'COST',info.get('cost'))
        targets={t['eid']:t for t in button['targets']} if button else {}
        enabled=bool(button and cost is not None and cost>=0 and self.known_gold and cost<=self.gold)
        data=dict(eid=eid,id=cid,cost=cost or 0,targets=list(targets),enabled=enabled)
        (self.acts if act else self.powers).append(data)
        if enabled:self.skills[eid]=(button,targets,cost,'activate' if act else 'hero_power')

    def use(self,route):
        op,e=route['steps'][0]
        if e not in self.skills:return None
        source,targets,cost,kind=self.skills[e]
        tid=route.get('target')
        if kind!=op or (targets and tid not in targets) or (not targets and tid is not None):return None
        text='发动 '+label(self.items[e]) if kind=='activate' else '技能 '+source['name']
        if tid:
            t=targets[tid]
            text+=' → '+('手牌 ' if t['zone']=='HAND' else '场上 ' if t['p']==self.p.owner else '商店 ')+label(t)
        self.p.expected_ids=(e,tid)
        return text,f'多步比较 · {cost} 金 · 使用后重算',self.status

    def bonus(self,c):
        """Transparent context adjustments. Count synergies, not fixed lineups."""
        cid=c['id']
        info=self.meta.get(cid,{})
        peers=[self.meta.get(x['id'],{}) for x in self.board if x['eid']!=c['eid']]
        dr=sum(bool(x.get('dr')) for x in peers)
        if cid in ('BG25_354','BG25_354_G'):
            return (min(3,dr)*1.25-0.55,'亡语联动')
        if cid=='BG36_097' and not any('弃掉' in x.get('text','') and '每当你弃掉' not in x['text'] for x in peers):
            return -2.0,'缺弃牌来源'
        if self.deity and info.get('race',0)&512 and self.aberrations>0:
            need=self.deity['threshold']
            return (0.85 if self.aberrations+1==need else 0.25,'神明联动潜力')
        if info.get('dr') and any('亡语额外触发' in x.get('text','') for x in peers):
            return 0.8,'亡语联动'
        return 0.,'场面与单卡评分'

    def discovery(self,brain):
        p=self.p
        is_tw=p.source=='BG34_BlackMarket'
        if p.source=='TB_BaconShop_HP_080':kind='猫咪发现'
        elif is_tw:kind='时空扭曲'
        elif any(x['id']==p.source for x in self.powers):kind='英雄技能发现'
        elif self.meta.get(p.source,{}).get('act') is not None:kind='发动发现'
        else:kind='发现'
        candidates=[]
        for i,a in enumerate(p.choice,1):
            t=p.tags[a['eid']]
            c=dict(a,zone='choice',pos=i,atk=number(t,'ATK'),hp=number(t,'HEALTH'),
                   buffs=[k for k in ('DIVINE_SHIELD','WINDFURY','REBORN','VENOMOUS','TAUNT') if t.get(k)=='1'],
                   cost=number(t,'BACON_OVERRIDE_BG_COST',number(t,'COST')))
            self.snapshot['cards'].append(self.compact(c))
            if not is_tw or self.known_gold and c['cost'] is not None and c['cost']<=self.gold:candidates.append(c)
        status=self.status.replace(f'{self.gold} 金',f'{self.gold} 枚时空币') if is_tw else self.status
        if not candidates:return kind+' · 请手选','费用或选项不完整',status
        out=brain.score(**self.snapshot)
        if not out:return kind+' · 请手选','局面未能评分',status
        scores={v[0]:v[1] for v in out['scores']}
        proj=dict(out.get('projection') or [])
        if proj:p.snapshot['choice_projection']=list(proj.items())
        ranked=[]
        for c in candidates:
            eid=c['eid'];info=self.meta.get(c['id'],{})
            if eid in scores:
                delta,why=self.bonus(c)
                z=scores[eid]+delta
            elif info.get('kind') in ('Spell','TavernSpell'):
                z=2.1+info['tier']*0.38
                why='法术等级估计'
            else:continue
            if eid in proj:
                # Use relative, not absolute scores across candidate types.
                z=proj[eid]+0.14*(z if eid in scores else 4.0)
                why='两回合试算'+(' · '+why if eid in scores else ' · 法术')
            ranked.append((z,c,why))
        p.choice_scores=[[c['eid'],round(z,3)] for z,c,_ in ranked]
        if len(ranked)!=len(candidates):return kind+' · 请手选','有未支持的选项，暂不排序',status
        _,pick,why=max(ranked,key=lambda r:r[0])
        if is_tw:
            pick=next((c for c in candidates if c['eid']==out.get('tw')),None)
            if not pick:return kind+' · 请手选','时空选项无法完整模拟',status
            why=f"时空模型 · {pick['cost']} 枚"
        elif not proj and all(c['eid'] not in scores for c in candidates):
            return kind+' · 请手选','法术效果尚不能可靠比较',status
        elif not proj and any(c['eid'] not in scores for c in candidates):why+=' · 法术按等级估计'
        p.expected_ids=('choice',pick['eid'])
        stats=f" {pick['atk']}/{pick['hp']}" if pick['atk'] is not None and pick['hp'] is not None else ''
        return kind+' · '+label(pick)+stats,why,status
