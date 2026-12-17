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

首次从 3544 批开始，暂停后再次启动会继续未完成的任务。每 8 批保存一次，暂停在当前训练块或评测步骤完成后生效。训练时限之外还需要完成独立复测。报告位于 sequence-training/训练摘要.md。小规模流程验证可以运行以下命令，输出单独保存在 sequence-test。

    ./sequence.cmd --test-mode --blocks 1 --batch-step 8 --eval-games 32

第 5 回合起，每回合至多选一个决策点，比较最多五条各五步的模拟路线。每条路线先走不同动作，再用基础策略续走，仅执行选中路线的首步。以最终吃鸡和前四各占一半更新 16 个路线评分参数。两组对手独立复测通过后，下一轮使用 sequence-training/current.json。悬浮窗使用原有评分器，连续决策的模拟搜索尚未接入真人局。

## 悬浮窗

运行 python overlay.py。默认从 D:/Hearthstone/Logs 读取 Power.log，其他安装目录需调整 overlay.py 的 LOG。复盘保存在 local-training/human-review，仅记录本地建议和可识别动作。原始日志、个人记录、可执行文件和训练过程存档均留在本机。
