"""Local smoke checks and optional anonymous Power.log replay diagnostics."""
import argparse
import time
from collections import Counter
from overlay import Brain, Parser, LOG, matches
from live_state import usable_activate


def checks(brain):
    tags = {'INTERACTABLE_OBJECT':'1','HAS_ACTIVATE_POWER':'1'}
    move = dict(zone='PLAY',pos=3,ok=True,targets=[])
    attack = dict(move,attack=True,ok=False)
    assert not usable_activate(tags,[move,attack])
    assert not usable_activate(tags,[move,dict(move,ok=False),attack])
    assert not usable_activate(tags,[move,dict(move,targeted=True),attack])
    assert usable_activate(tags,[move,move,attack])
    assert not usable_activate({**tags,'INTERACTABLE_OBJECT':'0'},[move,move,attack])
    s = dict(text='发动 3 号',expected_ids=[42,99])
    assert matches(s,'activate','','',42,99)
    assert not matches(s,'activate','','',42,98)
    assert matches(dict(text='发现',expected_ids=['choice',100]),'choice','','',100,None)
    assert brain.gods.get('132510')=='BGFYM_009'
    def card(i,cid,zone,atk,hp):
        return dict(eid=i,id=cid,zone=zone,atk=atk,hp=hp,pos=i)
    hand = [card(11,'BG37_035','hand',2,2)]
    board = [card(i,'BG37_400','board',1+i,2+i) for i in range(1,8)]
    shop = [card(8,'BG37_318','shop',100,100)]
    def evaluate(**params):
        snap=dict(turn=9,gold=2,life=24,tier=5,price=9,cards=board+shop,
                  plan=True,roll=True,sell=list(range(1,8)),fundable=[8])
        return brain.score(**{**snap,**params})
    def funding(r):
        return [v for v in (r.get('route') or {}).get('trials',[]) if v['cash']]
    assert funding(evaluate()), 'missing sell-before-buy candidate'
    assert not funding(evaluate(gold=1))
    assert not funding(evaluate(sell=[]))
    assert not funding(evaluate(fundable=[]))
    assert not funding(evaluate(cards=board+shop+[dict(hand[0],eid=100+i) for i in range(10)]))
    active=card(10,'BG37_035','board',3,4)
    opts=dict(id=active['id'],eid=10,targets=[1],enabled=True,cost=1)
    for enabled in (True,False):
        r=evaluate(cards=board[:1]+[active]+shop,acts=[dict(opts,enabled=enabled)])
        tested=(r['route'] or {}).get('tested',[])
        assert bool(tested)==enabled and all(x[:2]==[10,1] for x in tested)
    passive=dict(eid=84,id='TB_BaconShop_HP_080',targets=[],enabled=False,cost=0)
    r=evaluate(powers=[passive])
    assert not r['route']['tested']
    print('Synthetic checks passed')


def replay(brain, files):
    counts=Counter()
    times=[]
    for f in files:
        parser=Parser()
        def observed(action,*_):
            counts['actual_'+action]+=1
        parser.action_callback=observed
        prev=False
        with f.open(encoding='utf8',errors='replace') as lines:
            for line in lines:
                if 'GameState.' not in line:continue
                now='DebugPrintOptions()' in line or 'DebugPrintEntityChoices()' in line
                if prev and not now:
                    start=time.perf_counter()
                    text,note,status=parser.advise(brain)
                    times.append((time.perf_counter()-start)*1000)
                    snap=parser.snapshot
                    if snap:
                        trial=parser.trial or {}
                        counts['requested']+=int(snap.get('plan',False))
                        counts['planned']+=bool(trial)
                        counts['discovery_projection']+=bool(snap.get('choice_projection'))
                        counts['incomplete']+=text=='正在同步'
                        if snap['source']=='TB_BaconShop_HP_080':
                            candidates={a['id']:(a['atk'],a['hp']) for a in snap['cards'] if a['zone']=='choice'}
                            if candidates.get('BG37_326')==(4,7) and snap['turn']==9 and 'BG25_354' in candidates:
                                assert snap['tier']==4 and snap['life']==24 and snap['gold']==10
                                assert sum(a['zone']=='board' for a in snap['cards'])==7
                                assert snap['deity']['threshold']==3 and snap['deity']['id']=='BGFYM_009'
                                assert any(a['id']=='TB_BaconShop_HP_080' for a in snap['powers'])
                                assert snap['choice_projection']
                                counts['cat_case']+=1
                        legal={v['eid']:v for v in snap['powers']+snap['acts'] if v['enabled']}
                        for eid,tid,_ in trial.get('tested',[]):
                            assert eid in legal
                            assert tid in (legal[eid]['targets'] or [None])
                        if text.startswith(('技能 ','发动 ')):
                            eid,tid=parser.expected_ids
                            assert eid in legal and tid in (legal[eid]['targets'] or [None])
                            counts['skill' if text.startswith('技能 ') else 'activate']+=1
                        counts['untested_button']+=len(set(legal)-{a[0] for a in trial.get('tested',[])})
                        if '侧重下回合' in status:
                            best=max(trial['trials'],key=lambda v:v['score'])
                            short=max(trial['trials'],key=lambda v:v['now']-v['risk']+.25*max(-2,min(2,v['learned'])))
                            assert best['first']!=short['first'] and best['now']<short['now'] and best['next']>short['next']
                            counts['later']+=1
                        counts['sell_before_buy']+=bool(trial.get('funded') and text.startswith('卖出'))
                        if trial.get('funded'):
                            assert [x[0] for x in trial['steps']]==['sell','buy','play_card']
                            assert trial['steps'][1][1] in snap['fundable']
                prev=now
                parser.feed(line)
    print(dict(counts))
    if times:print('Windows',len(times),'p95 ms',round(sorted(times)[int(.95*len(times))],1))


if __name__=='__main__':
    cli=argparse.ArgumentParser()
    cli.add_argument('--logs',type=int,default=0)
    args=cli.parse_args()
    brain=Brain()
    try:
        checks(brain)
        if args.logs:replay(brain,sorted(LOG.glob('*/Power.log'))[-args.logs:])
    finally:
        brain.close()
