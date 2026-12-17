# AI-Tavern

Windows 本地酒馆战棋策略实验。当前训练入口位于 outputs/S15-RL。模拟器依赖 [AutoTavern 的 TavernGym 赛季更新](https://github.com/MCG-NJU/AutoTavern/pull/5)，使用 4dcbdc8c 版本，运行时核对游戏版本 37.2.2.260263。上游许可和声明见 AutoTavern-LICENSE 与 AutoTavern-NOTICE。

## 在新电脑上准备

安装 Windows Python 3.11 或更高版本（含 Tk）及支持 Rust 2024 的工具链。在上述赛季更新的源码目录运行 cargo build --release -p taverngym。使用同一 Rust 工具链，在本项目 outputs/S15-RL 目录运行下列 PowerShell 命令，将示例目录替换为实际的 release/deps 目录。该目录应仅含一套匹配的依赖。

    ./build.ps1 -Deps C:/AutoTavern/target/release/deps

## 本地训练

在 outputs/S15-RL 打开终端。每次启动只选一条命令。

    ./sequence.cmd --minutes 120 --batch-step 8
    ./sequence.cmd --minutes 360 --batch-step 8
    ./sequence.cmd --pause

训练程序为 economy.exe。首次从 3544 批开始，暂停后再次启动会继续未完成的任务，沿用该任务的时间预算。每批 256 个训练开局，每批存档，每 8 批做一次开发评测。暂停在当前批次或评测步骤完成后生效。训练时限之外还需要完成独立复测。报告位于 economy-training/训练摘要.md。旧版的 sequence-training 独立保留。小规模流程验证可以运行以下命令，输出单独保存在 economy-test。

    ./sequence.cmd --test-mode --blocks 1 --batch-step 3 --eval-games 96

第 5 至 8 回合每回合最多比较两次，第 9 回合起最多三次。单次最多模拟六条路线，每条最多八步。候选包括基础策略、发动、升级、刷新、买入后打出、卖回过牌和满场替换。按实体编号追踪买卖对象，遇到必须处理的选择先完成选择，目标失效则重新决策。路线中明确指定的操作会依次执行，其余模拟步只用于估值。

训练以同一开局的基础策略作对照，吃鸡和前四各占一半，只更新 32 个路线评分参数。每个决策点有 22% 的概率按路线分数抽样探索，其余取最高分。正式复测在两个对手桌各用 2048 个独立开局，比较起点和开发桌最佳候选。通过筛选才会更新 economy-training/current.json，供下轮训练使用。报告中的完成次数统计操作执行情况，收益由独立复测衡量。

## 悬浮窗

运行 python overlay.py。悬浮窗固定使用已复测的 models/growth-b3752.json 和 score_live.exe，训练中的存档不会自动替换它。第 5 回合起，局面信息足够时使用同一套路线评分参数，在本机模拟后续动作。大字为当前一步，小字中的预计操作要等下一次确认。换怪时先核对替换随从已经在手，后续步骤会检查实体编号和可操作状态。出现发现、三连或偏离路线时可能重新计算。

模型只能近似还原可见局面。英雄效果、上场胜负和隐藏牌池等信息未完整接入。无法构建路线时退回单卡评分、规则提示或手选。助手仅显示建议，由玩家操作。

默认从 D:/Hearthstone/Logs 读取 Power.log，其他安装目录需调整 overlay.py 的 LOG。复盘保存在 local-training/human-review，仅记录本地建议和可识别动作。原始日志、个人记录、可执行文件和训练过程存档均留在本机。
