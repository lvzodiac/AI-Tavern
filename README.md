# AI-Tavern

Windows 本地酒馆战棋策略实验。当前训练入口位于 outputs/S15-RL。模拟器依赖 [AutoTavern 的 TavernGym 赛季更新](https://github.com/MCG-NJU/AutoTavern/pull/5)，使用 4dcbdc8c 版本，运行时核对游戏版本 37.2.2.260263。上游许可和声明见 AutoTavern-LICENSE 与 AutoTavern-NOTICE。

## 在新电脑上准备

安装 Windows Python 3.11 或更高版本（含 Tk）及支持 Rust 2024 的工具链。在上述赛季更新的源码目录运行 cargo build --release -p taverngym。使用同一 Rust 工具链，在本项目 outputs/S15-RL 目录运行下列 PowerShell 命令，将示例目录替换为实际的 release/deps 目录。该目录应仅含一套匹配的依赖。

    ./build.ps1 -Deps C:/AutoTavern/target/release/deps

## 当前阶段：独立训练七个陪练

先读 [接手说明](接手说明.md) 了解总目标、最新结果和接手顺序。当前主模型保留 3752，本阶段先提高陪练的阵容运营和终盘强度。

在 outputs/S15-RL 使用下面的独立训练入口，桌面有对应快捷方式。

    ./specialists.cmd --minutes 120
    ./specialists.cmd --minutes 360
    ./specialists.cmd --minutes 360 --shutdown-after
    ./specialists.cmd --pause

specialist-coach.exe 用现有模拟器进行配对评测。每次只调整一个陪练的七个参数，其他七个座位的策略在配对中固定。候选利用八步路线试算，考虑发动、经济循环、出售筹资、核心牌保留、换怪和升本。排名占主要权重，开放种族的指定核心联动及终盘成长作为辅助目标。开发评测和筛选复测使用不同随机种子，合格候选才保存。最终再对每个陪练单独使用原七席桌复测，并测试七个新陪练一起上桌。

正式存档和报告在 specialist-training，每次尝试保存，可暂停继续。训练结束后额外进行独立复测，自动关机版在报告写完后关机。best_profiles.json 是独立的陪练候选，主模型训练和悬浮窗不会自动加载它。流程测试写入 specialist-test。

    ./specialists.cmd --test-mode --trials 7 --minutes 10

## 七席攻略陪练

在 outputs/S15-RL 运行以下命令，首次用 3752 开始。桌面上的「七席训练2小时」「七席训练6小时」「暂停七席训练」分别对应下面三条命令。新电脑构建后也可直接运行命令。

    ./sequence.cmd --specialists --minutes 120 --batch-step 8
    ./sequence.cmd --specialists --minutes 360 --batch-step 8
    ./sequence.cmd --specialists --pause

只启动一个训练窗口。暂停在本批或本次评测结束后生效。重新点训练会接着未结束的任务跑，沿用原时间预算。独立复测时间另计。进度看 league-training/最近进度.txt，完成后看 league-training/训练摘要.md。每批保存一次，运行时不需要联网。测试命令只写入 league-test。

    ./sequence.cmd --specialists --test-mode --blocks 1 --batch-step 2 --eval-games 96

七席使用同一份冻结的 3752 基础权重与七套不同决策规则，座次轮换，各自从正常商店、手牌和发现里选牌。参考[炉指导的九张一图流](https://news.17173.com/content/12142026/221325761.shtml)与[终盘样本](https://www.battlebytes.net/comps/)，按 [37.2.2](https://hs.blizzard.cn/news/24323167/index.html) 的本地卡库校验卡牌。攻略中的部分组合转为条件加分、购买优先级和首攻调整。阵容依赖未开放或来牌不足时可转型，备选包含鱼人、野猪人、野兽。

| 首选 | 陪练关注的联动 |
| --- | --- |
| 圣盾磁力 | 硬锤英雄与磁力，星元自动机与原型构筑机 |
| 畸变神明 | 触手和复生增加召唤频率，软泥配合弃牌，疑之影利用手牌流入 |
| 回合结束龙 | 虚空幼龙、达卡莱和高效机师，也考虑悬赏令法术 |
| 亡灵挤爆 | 冬拥食尸鬼、鹦鹉、瑞文和溢出召唤收益 |
| 低费海盗 | 自由斗士、佩吉、低价法术和悬赏令 |
| 自伤恶魔 | 审判官、伤害回溯、提克迪奥斯和吞食 |
| 关键词元素 | 额外关键词、决斗者、观潮和酒馆元素成长 |

specialists.rs 只编入 league.exe。每局只有主座位学习，攻略不进入主座位的输入、奖励或梯度。主模型沿用原有基础策略和成长加分，仅调整路线评分的 32 个参数。主座训练使用原八步推演，实战悬浮窗的额外下一回合试算不参与梯度更新。开发桌使用攻略陪练，复测用新种子对比攻略桌和历史混合桌。通过原有门槛才会更新 league-training/current.json，不更改旧任务和悬浮窗。

## 原版连续训练

在 outputs/S15-RL 打开终端。每次启动只选一条命令。

    ./sequence.cmd --minutes 120 --batch-step 8
    ./sequence.cmd --minutes 360 --batch-step 8
    ./sequence.cmd --pause

训练程序为 economy.exe。首次从 3544 批开始，暂停后再次启动会继续未完成的任务，沿用该任务的时间预算。每批 256 个训练开局，每批存档，每 8 批做一次开发评测。暂停在当前批次或评测步骤完成后生效。训练时限之外还需要完成独立复测。报告位于 economy-training/训练摘要.md。旧版的 sequence-training 独立保留。小规模流程验证可以运行以下命令，输出单独保存在 economy-test。

    ./sequence.cmd --test-mode --blocks 1 --batch-step 3 --eval-games 96

第 5 至 8 回合每回合最多比较两次，第 9 回合起最多三次。单次最多模拟六条路线，每条最多八步。候选包括基础策略、发动、升级、刷新、买入后打出、卖回过牌和满场替换。按实体编号追踪买卖对象，遇到必须处理的选择先完成选择，目标失效则重新决策。路线中明确指定的操作会依次执行，其余模拟步只用于估值。

训练以同一开局的基础策略作对照，吃鸡和前四各占一半，只更新 32 个路线评分参数。每个决策点有 22% 的概率按路线分数抽样探索，其余取最高分。正式复测在两个对手桌各用 2048 个独立开局，比较起点和开发桌最佳候选。通过筛选才会更新 economy-training/current.json，供下轮训练使用。报告中的完成次数统计操作执行情况，收益由独立复测衡量。

## 悬浮窗

运行 python overlay.py。悬浮窗固定读取 models/growth-b3752.json 和 score_live.exe。只显示建议，由玩家操作。大字是当前一步，小字里的下一步需要等日志确认。训练不会自动替换实战模型。

- live_state.py 分开读取可见牌和合法动作。按实体编号处理发动、技能、发现和换怪，读取英雄、护甲、神明及唤醒门槛。神明提示列出当前畸变怪数量，实际唤醒还取决于战斗中死亡和召唤。
- 从第 5 回合起，或满场、存在可用技能时，在本机比较多条路线。尝试出售筹资前，先在局面副本确认出售收入和后续购买、上场。实际购买仍要重新验证。额外的卖前买后候选最多六条。
- lookahead.rs 用三组固定种子，从当前决策开始推演本回合最多八步，结算回合结束效果，用本局最近见过的最多三个对方阵容做战斗抽样，再模拟下一轮招募最多十八步。普通发现按实际身材、来源和场面推演，时空扭曲使用单独的时空模型。发现、目标选择等后续步骤可能另计。没有参考对手时跳过战斗。显示“侧重下回合”表示在同一候选集中去掉下回合估值会改变首步，且当前估值较低。
- 跨回合评分是新增的推理策略，混合了已训练权重和人工估值。隐藏牌池、上场胜负、部分英雄进度、战斗开始效果和临时强化只能近似还原。过去阵容不代表下一个对手。选英雄仍按护甲参考。无法还原时会使用规则、单卡评分或提示手选。

默认从 D:/Hearthstone/Logs 读取 Power.log。复盘保存在 local-training/human-review，包含局面、候选估值、建议和可识别动作。日志、复盘和可执行文件均留在本机。

编译后运行 python check_live.py 检查模拟局面。运行 python check_live.py --logs 6 可离线重放最近六份日志，检查动作合法性和跨回合决策。统计单位是日志中的选项窗口，可能包含同一局面的多次刷新。离线回放不写入真人复盘。
