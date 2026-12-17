import json, statistics as st
from pathlib import Path
ROOT = Path(__file__).resolve().parent

def read(name, start):
    rows = json.loads((ROOT / f'{name}.json').read_text(encoding='utf8'))
    assert [r['seed'] for r in rows] == list(range(start, start+4096))
    assert all(1 <= r['place'] <= 8 and r['rejected'] == 0 for r in rows)
    return rows

def line(name, rows):
    p = [r['place'] for r in rows]
    return f"| {name} | {st.mean(p):.3f} | {p.count(1)/len(p):.2%} | {sum(x<=4 for x in p)/len(p):.2%} | {p.count(8)/len(p):.2%} |"

def gain(old, new):
    diffs = [a['place'] - b['place'] for a,b in zip(old,new,strict=True)]
    mid = st.mean(diffs)
    half = 1.96 * st.stdev(diffs) / len(diffs)**.5
    return f'{mid:.3f} 名（约 95% 区间 {mid-half:.3f} 至 {mid+half:.3f}）'

def main():
    old, untrained, trained, fixed = [read('r2-'+k, 8600000) for k in ('old','untrained','trained','fixed-trained')]
    bo, bn = [read('r2-confirm-bots-'+k, 9200000) for k in ('old','new')]
    lo, ln = [read('r2-confirm-league-'+k, 9200000) for k in ('old','new')]
    model = json.loads((ROOT/'models/b0184.json').read_text())
    assert model['batch']==184 and model['version']=='37.2.2.260263-r2'
    out = ['# 本地训练 · 买怪与升本',
           '',
           '在 S15 单人 37.2.2.260263 模拟器上，选用第 184 批加升本选择的版本。它和旧版的区别是，当买怪和升本都可行时，能根据血量、金币、升本费用和场面比较两个方向。其它动作仍有规则参与。',
           '',
           '先从第 160 批续练到 168 批并保存，再从存档续练至 240 批。每批 256 局，共新增 20,480 场完整训练对局。第 184 批在每 8 批一次的开发检查中得分最佳，实际使用的是它，达到该存档共新增 6,144 局。训练对手固定为已有规则及历史权重。测试使用与训练、开发检查独立的开局。',
           '',
           '| 测试 | 平均名次 ↓ | 吃鸡 | 前四 | 第八 |',
           '|---|---:|---:|---:|---:|',
           line('测试一 · 历史桌 · 旧版', old),
           line('测试一 · 历史桌 · 加入升本后未练', untrained),
           line('测试一 · 历史桌 · 第 184 批', trained),
           line('测试一 · 历史桌 · 第 184 批切回固定升本', fixed),
           line('复测 · 历史桌 · 旧版', lo),
           line('复测 · 历史桌 · 第 184 批', ln),
           line('复测 · 脚本桌 · 旧版', bo),
           line('复测 · 脚本桌 · 第 184 批', bn),
           '',
           f'每组 4,096 局，共 32,768 局，受测位无非法动作。第 184 批相对旧版的平均名次提升，在历史桌测试一为 {gain(old,trained)}，历史桌复测为 {gain(lo,ln)}，脚本桌复测为 {gain(bo,bn)}。同权重切回固定升本后，历史桌测试一的优势消失。区间使用同开局编号的配对差计算。',
           '',
           f'新版整体更稳，复测的吃鸡率小幅下降。两批历史桌中，新版第 3 回合后空场结束共 {sum(r["empty"] for r in trained+ln)} 次，卖出后无法按原计划买入共 {sum(r["miss"] for r in trained+ln)} 次。对手来自同一套模拟器，真实天梯表现仍待检验。',
           '',
           '模型文件是 models/b0184.json，旧版 models/b0160.json 已保留。打开 本地打一局.cmd 可让新版跑完一场历史桌模拟，并输出中文文字回放。运行结果写入 最近一局.md。训练已结束。']
    (ROOT/'升本训练结果.md').write_text('\n'.join(out)+'\n',encoding='utf8')
if __name__ == '__main__':
    main()
