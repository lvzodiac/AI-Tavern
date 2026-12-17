from pathlib import Path
import json, statistics as st
p=Path('play-r2.py')
script=p.read_text(encoding='utf-8-sig')
script=script.replace("root/'ranker.exe'", "root/'ranker_guard.exe'").replace("models/b0184.json","models/guard-b0232.json").replace("'--upgrade']", "'--upgrade', '--guard']")
assert "ranker_guard.exe" in script and "'--guard'" in script
Path('play-guard.py').write_text(script,encoding='utf8')
def read(f,start):
    r=json.loads(Path(f+'.json').read_text())
    assert [x['seed'] for x in r]==list(range(start,start+4096))
    assert all(1<=x['place']<=8 and x['rejected']==0 for x in r)
    return r
def avg(r): return st.mean(x['place'] for x in r)
def top(r): return st.mean(x['place']<=4 for x in r)
def eighth(r): return st.mean(x['place']==8 for x in r)
def miss(r): return sum(x['miss'] for x in r)
def pair(a,b):
    d=[x['place']-y['place'] for x,y in zip(a,b,strict=True)]
    m=st.mean(d)
    h=1.96*st.stdev(d)/len(d)**.5
    return f'{m:.3f} 名（约 95% 区间 {m-h:.3f} 至 {m+h:.3f}）'
spec=[("历史桌一","guard-reference","guard-first",9300000),("历史桌二","guard-confirm-league-reference","guard-confirm-league-guard",9400000),("自带机器人","guard-confirm-bots-reference","guard-confirm-bots-guard",9400000)]
out=['# 满场换怪修复与续训','', '单人 37.2.2 模拟。满场换怪前，用两组独立随机数在复制的局面里试卖。只有目标仍在原商店、可以买入，且没有弹出其它待选操作，才允许执行。检查不使用原局未来的随机序列。规则会跳过部分可能有收益的换怪，也无法保证未采样的随机结果。','', '| 对手 | 旧版换怪失败次数 | 修复后 | 平均名次（旧 → 修复） |','|---|---:|---:|---:|']
n=0
for label,old,new,start in spec:
    a,b=read(old,start),read(new,start)
    n+=sum(x['planned'] for x in b)
    out.append(f'| {label} | {miss(a)} | {miss(b)} | {avg(a):.3f} → {avg(b):.3f} |')
out+=['',f'每组每版本 4,096 局，权重均为第 184 批。修复版在合计 12,288 局的 {n:,} 次换怪计划里，未观察到先卖后买失败。单独开启检查未见稳定的名次收益。','',
'从第 184 批额外练到第 240 批，共新增 14,336 局。使用历史模型作训练对手，每 8 批存档。开发检查选出第 232 批。下面在另取的开局上对比两份权重，均开启换怪检查。','',
'| 对手 | 版本 | 平均名次 ↓ | 前四 | 第八 |','|---|---|---:|---:|---:|']
gains=[]
for key,label in [('league','历史桌'),('bots','自带机器人')]:
    a,b=[read(f'guard-final-{key}-{v}',10100000) for v in ('reference','trained')]
    for r,ver in [(a,'第 184 批'),(b,'第 232 批')]:
        out.append(f'| {label} | {ver} | {avg(r):.3f} | {top(r):.2%} | {eighth(r):.2%} |')
        assert miss(r)==0
    gains.append(f'{label}提升 {pair(a,b)}')
out+=['', '每组每版本 4,096 局，受测位无动作被拒绝，也没有换怪失败。平均名次配对差为'+'，'.join(gains)+'。两组续训后的速八率均略升。历史桌仍是一组共享模拟规则的历史模型，真人天梯表现未知。','',
'「本地打一局.cmd」已切换到带换怪检查的第 232 批。旧程序、旧存档和旧试玩脚本均保留。训练和测试已结束。']
Path('换怪修复与续训.md').write_text('\n'.join(out)+'\n',encoding='utf8')
