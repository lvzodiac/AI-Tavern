import json,statistics as st,math
from pathlib import Path
import subprocess
root=Path(__file__).resolve().parent
def load(key):return json.loads((root/(key+'.json')).read_text(encoding='utf8'))
out=['# 第 15 赛季 · 新版买卖策略实测','', '第 160 批模型在历史版本桌平均第 4.42 名，旧版规则 2 平均第 5.23 名。将同一套新版规则的训练前后单独比较，训练贡献约 0.14 名。当前只验证了模拟器内的表现。','', '规则版本为 37.2.2.260263，单人八席。每组各打 3,072 局，开局编号 7,200,000 至 7,203,071，按编号轮换座位。两种对手阵容共 18,432 局。不同打法会改变随机事件。','', '| 对手 | 策略 | 平均名次 ↓ | 第一 | 前四 | 第八 | 非法动作 |','|---|---|---:|---:|---:|---:|---:|']
notes=[]
for pool,label in [('bots','自带机器人'),('league','历史版本桌')]:
 rows=[]
 for f,title in [('base','旧规则 2'),('init','新规则，初始参数'),('final','新规则，训练后')]:
  r=load(pool+'-'+f);rows.append(r)
  assert [x['seed'] for x in r]==list(range(7200000,7203072))
  p=[x['place'] for x in r]
  assert all(1<=k<=8 for k in p)
  out.append(f"| {label} | {title} | {st.mean(p):.3f} | {p.count(1)/len(r):.2%} | {sum(k<=4 for k in p)/len(r):.2%} | {p.count(8)/len(r):.2%} | {sum(x['rejected'] for x in r)} |")
 d=[a['place']-b['place'] for a,b in zip(*rows[1:])]
 z=1.96*st.stdev(d)/math.sqrt(len(d));m=st.mean(d)
 notes.append(f'- {label}上，单独训练带来的平均提升为 {m:.3f} 名，约 95% 区间为 {m-z:.3f} 到 {m+z:.3f}。')
 if pool=='league':
  print('Rows',len(r),[sum(x[k] for x in r) for k in ['multi','miss','empty','spare']])
  for row in r[:3]:
   subprocess.run([str(root/'ranker.exe'),'trace','models/b0160.json',str(row['seed']),'--league'],cwd=root,check=True)
   t=load('trace-'+str(row['seed']))
   assert t['game']==row
   print(t['log'][-1]['hero'],row['place'])
out+=['','## 训练是否有效','']+notes+['','区间按同编号名次差的标准误计算，正值代表训练后更好。自带机器人组的区间跨零，历史版本桌有小幅优势。不同训练随机种子下能否重复仍待测。历史桌是同一模型家族的初始参数和第 8、16、32、48、64、80 批参数，共用修订后的执行规则。','', '## 训练记录','', '四线程 CPU，160 批，每批 256 场完整训练对局，合计 40,960 场。每 8 批保存参数及优化器状态。每次有多个候选购买对象时，模型根据具体卡牌、属性、场面和同族数量等信息抽样，用最终名次更新购买偏好。卖怪沿用同一评分配合固定规则。英雄技能、发现、升本、时空扭曲与站位尚未实现独立学习。','', '训练使用 v1 版程序，完成后修订了厨师曲奇的目标选择和过早结束问题，增加历史桌。训练数据起点 3,000,000。过程检查起点 5,000,000，开发对照起点 6,100,000。最终比较使用另外一批开局。','', '## 已知问题与验证办法','', '历史版本桌上，受测席位有 100 次卖出后未能按原计划买入，也有 3 次第 3 回合或更晚空场结束。后续需要检查卖出触发的商店变化和英雄技能。现有对手策略相似，不代表真实高分段。','', '建议把同补丁真人历史对局按分段、回合、玩家和日期分开，比较战力、升本、掉血和淘汰节奏。检验时隐藏后续商店及对手手牌，为争议选择重抽未来事件，用不同对手、不同后续打法跑多个分支。数据不足时保留判断。','', '## 文件','', 'ranker.rs 为当前代码，配合 [TavernGym 社区更新](https://github.com/MCG-NJU/AutoTavern/pull/5) 的 4dcbdc8c 版本。models/b0160.json 为最后一次存档。bots 和 league 开头的六个文件保存最终逐局数据。trace-7200000 至 trace-7200002 为历史版本桌前三局受测座位的操作记录。未登录游戏，未使用真人账号。']
(root/'本轮训练与验证.md').write_text('\n'.join(out),encoding='utf8')
