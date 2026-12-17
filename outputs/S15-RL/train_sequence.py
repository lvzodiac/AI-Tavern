"""Run a bounded Battlegrounds training session without network access."""
import argparse
from contextlib import contextmanager
import ctypes
import json
import math
import msvcrt
import os
from pathlib import Path
import secrets
import shutil
import statistics as stats
import subprocess
import time

ROOT = Path(__file__).resolve().parent
EXE = ROOT / "economy.exe"
ROUTE_METRICS = ("searches", "alternatives", "chains", "cycles", "late_swaps", "interrupted", "rejected")
PLAN_SIZE = 32
START = ROOT / "models/growth-b3544.json"
RIVALS = (296, 304, 312, 320, 328)
COMMON = ("--trained-rivals", "--growth-test=2", "--upgrade", "--guard", "--timewarp")
ROOMS = {"历史时空桌": (), "混合成长桌": ("--growth-rivals=2",)}
DEV = ("--growth-rivals=1",)
MAX_BATCH = 100_000
SPECIALISTS = False
PAUSE_NAME = "酒馆战棋 · 暂停连续训练"
SEATS = ("圣盾磁力", "畸变神明", "回合结束龙", "亡灵挤爆", "低费海盗", "自伤恶魔", "关键词元素")
TRIBES = ("野兽", "恶魔", "龙", "元素", "机械", "鱼人", "海盗", "野猪人", "亡灵", "畸变怪")
GUIDE_ROOM = "七位攻略陪练"


def configure_league():
    global SPECIALISTS, EXE, START, ROOMS, DEV, PAUSE_NAME
    SPECIALISTS = True
    PAUSE_NAME = "酒馆战棋 · 暂停七席训练"
    EXE = ROOT / "league.exe"
    START = ROOT / "models/growth-b3752.json"
    DEV = ("--growth-rivals=1", "--specialists")
    ROOMS = {GUIDE_ROOM: DEV, "历史混合对照": ("--growth-rivals=2",)}


def validate_table(rows):
    for row in rows:
        opponents = row.get("rivals", [])
        if (sorted(r[0] for r in opponents) != list(range(7)) or
                sorted([row["place"]] + [r[2] for r in opponents]) != list(range(1,9)) or
                any(not 0 <= r[1] < len(TRIBES) for r in opponents)):
            raise ValueError("七席对手或名次记录不完整。")


def describe_seats(rows):
    from collections import Counter
    validate_table(rows)
    lines = ["", "## 七个陪练席位", "", "偏好可随开放种族与来牌切换。末轮方向按最终场面估计，含核心牌不等于完整成型。", "",
             "| 首选路线 | 最常见终盘方向 | 含对应核心 | 平均名次 | 吃鸡率 | 前四率 |",
             "| --- | --- | --- | --- | --- | --- |"]
    for i, label in enumerate(SEATS):
        sample = [r for row in rows for r in row["rivals"] if r[0] == i]
        direction = Counter(r[1] for r in sample).most_common(1)[0][0]
        lines.append(f"| {label} | {TRIBES[direction]} | {stats.mean(r[4]>0 for r in sample):.1%} | "
                     f"{stats.mean(r[2] for r in sample):.2f} | {stats.mean(r[2]==1 for r in sample):.1%} | "
                     f"{stats.mean(r[2]<=4 for r in sample):.1%} |")
    return lines



MIRRORED = {"state.json", "active.json", "current.json"}


def load(path):
    try:
        return json.loads(path.read_text(encoding="utf8"))
    except (ValueError, FileNotFoundError):
        backup = path.with_suffix(".backup.json")
        if path.name not in MIRRORED or not backup.is_file():
            raise
        data = json.loads(backup.read_text(encoding="utf8"))
        print(f"{path.name} 损坏，已读取备用副本。", flush=True)
        return data


def durable_write(path, data):
    part = path.with_suffix(".tmp")
    with part.open("wb") as handle:
        handle.write(data)
        handle.flush()
        os.fsync(handle.fileno())
    part.replace(path)


def save(path, value):
    data = (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf8")
    durable_write(path, data)
    if path.name in MIRRORED:
        durable_write(path.with_suffix(".backup.json"), data)


def has_record(path):
    return path.exists() or path.with_suffix(".backup.json").exists()


@contextmanager
def lock(folder):
    with (folder / "run.lock").open("a+b") as handle:
        try:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            raise SystemExit("已有训练在运行，请先用对应的暂停按钮停止，避免同时运行两套训练。") from None
        yield


def call(run, *arguments):
    executable = EXE
    result = subprocess.run([str(executable), *map(str, arguments)], cwd=run,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    lines = result.stdout.decode("utf8", errors="replace")
    with (run / "run.log").open("a", encoding="utf8") as handle:
        handle.write(lines)
        if result.returncode:
            handle.write(f"\n{executable.name} {arguments[0]} exit={result.returncode}\n")
        handle.flush()
        os.fsync(handle.fileno())
    if result.returncode:
        raise RuntimeError(f"模拟器退出码 {result.returncode}。详情见 {run / 'run.log'}")
    return lines


def evaluate(run, model, seed, games, label, flags):
    path = run.resolve() / (label + ".json")
    if not path.exists():
        part = path.with_suffix(".writing")
        call(run, "eval", model, seed, games, part, *COMMON, *flags)
        with part.open("r+b") as handle:
            os.fsync(handle.fileno())
        path_data = load(part)
        verify_rows(path_data, seed, games)
        part.replace(path)
    else:
        path_data = load(path)
        verify_rows(path_data, seed, games)
    if "--specialists" in flags:
        validate_table(path_data)
    return path_data


def verify_rows(rows, seed, games):
    if len(rows) != games or any(row["seed"] != seed + i or not 1 <= row["place"] <= 8
                                 for i, row in enumerate(rows)):
        raise ValueError("评测对局数量、种子或名次异常")


def average(rows):
    return stats.mean(row["place"] for row in rows)


def loss(row):
    return 1 - 0.5 * ((row["place"] == 1) + (row["place"] <= 4))


def dev_loss(rows):
    return stats.mean(map(loss,rows))


def compare(base, candidate):
    delta = [loss(a) - loss(b) for a, b in zip(base, candidate, strict=True)]
    gain = stats.mean(delta)
    margin = 1.96 * stats.stdev(delta) / math.sqrt(len(delta))

    def brief(rows):
        boards = [b[4] for row in rows for b in row["boards"] if b[0] == 14]
        def board_median(t):
            return stats.median([b[3] for row in rows for b in row["boards"] if b[0]==t] or [0])
        return {"rank": average(rows), "r10": board_median(10), "r12":board_median(12),
                "r14":board_median(14), "win":stats.mean(row["place"]==1 for row in rows),
                "top4": stats.mean(row["place"] <= 4 for row in rows),
                "eighth": stats.mean(row["place"] == 8 for row in rows),
                "rejected": sum(row["rejected"] for row in rows),
                "buy_misses": sum(row["miss"] for row in rows),
                "r14_n": len(boards),
                "r14_largest_median": stats.median(boards) if boards else None,
                "r14_thousand": sum(b >= 1000 for b in boards)}

    return {"base": brief(base), "candidate": brief(candidate), "gain": gain,
            "lo": gain - margin, "hi": gain + margin}


def init(folder, args):
    current = folder / "current.json"
    initial = Path(load(current)["model"]) if has_record(current) else START
    batch = load(initial)["batch"]
    if batch + args.batch_step > MAX_BATCH:
        raise RuntimeError("当前训练器已到批次上限，旧存档仍可使用。")
    session_id = secrets.randbits(28)
    seed = (session_id + 1) << 28
    run = folder / f"run-{time.strftime('%Y%m%d-%H%M%S')}-{session_id:08x}"
    (run / "models").mkdir(parents=True)
    shutil.copyfile(initial, run / "models/base.json")
    if SPECIALISTS:
        shutil.copyfile(START, run / "models" / START.name)
    for rival in RIVALS:
        name = f"timewarp-b{rival:04d}.json"
        shutil.copyfile(ROOT / "models" / name, run / "models" / name)
    state = {"seed": seed, "base_batch": batch, "last": batch, "best": None, "history": [],
             "seconds": 0., "budget": args.minutes * 60, "limit": args.blocks,
             "step": args.batch_step, "games": args.eval_games, "patience": args.patience,
             "done": False, "test": args.test_mode, "source": initial.name}
    save(run / "state.json", state)
    save(folder / "active.json", {"run": run.name})
    return run, state


def checkpoint(batch):
    return f"models/growth-b{batch:04d}.json"


def pause_requested(folder):
    flag = folder / "pause.flag"
    if not flag.exists():
        return False
    flag.unlink()
    print("已保存进度，训练暂停。可从桌面继续。", flush=True)
    return True


def request_pause(folder):
    if not folder.exists():
        print("当前没有训练在运行。")
        return
    def running():
        try:
            with lock(folder):
                return False
        except SystemExit:
            return True
    if not running():
        print("当前没有训练在运行。")
        return
    (folder / "pause.flag").touch()
    print("已请求暂停。等当前训练或复测步骤完成后自动停止，可关闭此窗口。", flush=True)
    while running():
        time.sleep(1)
    run = folder / load(folder / "active.json")["run"]
    print(f"训练已停止，最近保存到第 {load(run / 'state.json')['last']} 批。")


def run_batch(run, state):
    batch = state["last"]
    start_model = checkpoint(batch) if batch > state["base_batch"] else "models/base.json"
    target = batch + 1
    model = checkpoint(target)
    metrics = None
    if not (run / model).exists():
        command = ("train", target, start_model, *COMMON, *DEV, "--growth-train",
                   "--keep-optimizer", f"--training-seed={state['seed']}", "--skip-dev")
        try:
            lines = call(run, *command)
        except RuntimeError as error:
            if not any(str(code) in str(error) for code in (3221225501, 3221226356, 3221225477,
                                                            -1073741795, -1073740940, -1073741819)):
                raise
            print("模拟器中断，检查最近一批存档，最多重试一次。", flush=True)
            lines = "" if (run / model).exists() else call(run, *command)
        if lines:
            record = next(line for line in lines.splitlines() if line.startswith("routes "))
            metrics = dict(zip(ROUTE_METRICS, map(int, record.split()[1:]), strict=True))
            if metrics["rejected"]:
                raise RuntimeError("出现非法动作，请查看 run.log")
    before = load(run / start_model)["theta"]
    # Commit the model to disk before advancing either progress file.
    with (run / model).open("r+b") as handle:
        os.fsync(handle.fileno())
    saved = load(run / model)
    after = saved["theta"]
    frozen = len(after) - PLAN_SIZE
    if (saved["batch"] != target or after[:frozen] != before[:frozen]
            or len(before) not in (frozen, len(after)) or not all(map(math.isfinite, after))):
        raise RuntimeError("存档批次或权重校验失败。")
    if metrics is not None:
        totals = state.setdefault("totals", dict.fromkeys(ROUTE_METRICS, 0))
        for name, count in metrics.items():
            totals[name] += count
    else:
        state["missing_metrics"] = True
    state["last"] = target


def train(folder, run, state):
    state_file = run / "state.json"
    started = time.monotonic()
    dev_seed = state["seed"] + 100_000_000
    prefix = state["seed"]
    spent = state["seconds"]
    dev_size = 128 if state["test"] else 1024

    def persist():
        state["seconds"] = spent + time.monotonic() - started
        if SPECIALISTS:
            best_so_far = state.get("best") or {}
            progress = (f"七席攻略陪练 · 第 {state['last']} 批，已训练 {(state['last'] - state['base_batch'])*256:,} 局。\n"
                        f"已用 {state['seconds']/60:.1f} 分钟，计划 {state['budget']/60:g} 分钟，独立复测另计。\n"
                        f"开发桌最佳批次 {best_so_far.get('batch','待评测')}。通过复测才会更换下轮起点。\n"
                        f"本次目录 {run.name}。\n")
            durable_write(folder / "最近进度.txt",progress.encode("utf8"))
        save(state_file, state)

    title = "七席攻略陪练" if SPECIALISTS else "经济循环与换怪"
    print(f"{title} | 起点 {state['source']} | 每批存档，每 {state['step']} 批评测 | 目标 {state['budget']/60:g} 分钟", flush=True)
    if "dev_base" not in state:
        print("正在测起点，完成后自动开始训练。", flush=True)
        state["dev_base"] = dev_loss(evaluate(run, "models/base.json", dev_seed, dev_size, "dev-base", DEV))
        persist()
    reason = "达到训练时限"
    while "reason" not in state:
        if pause_requested(folder):
            return
        last_eval = state["history"][-1]["batch"] if state["history"] else state["base_batch"]
        target = min(last_eval + state["step"], MAX_BATCH)
        if state["last"] == last_eval:
            if state["history"] and state["seconds"] >= state["budget"]:
                break
            if state["limit"] and len(state["history"]) >= state["limit"]:
                reason = "达到训练批次数"
                break
            if last_eval >= MAX_BATCH:
                reason = "达到训练器批次上限"
                break
            if state["best"] and state["patience"] and len(state["history"]) - state["best"]["index"] >= state["patience"]:
                reason = "开发桌连续多轮未明显刷新最好成绩"
                break
        while state["last"] < target:
            run_batch(run, state)
            persist()
            games = (state["last"] - state["base_batch"]) * 256
            print(f"已保存第 {state['last']} 批，完成 {games:,} 局，用时 {state['seconds']/60:.1f} 分钟。", flush=True)
            if pause_requested(folder):
                return
            if state["seconds"] >= state["budget"]:
                break
        batch = state["last"]
        print(f"正在评测第 {batch} 批。", flush=True)
        rows = evaluate(run, checkpoint(batch), dev_seed, dev_size, f"dev-{batch}", DEV)
        if any(row["rejected"] for row in rows):
            raise RuntimeError("开发桌出现非法动作。")
        score = dev_loss(rows)
        entry = {"batch": batch, "rank": score, "index": len(state["history"]) + 1}
        state["history"].append(entry)
        if state["best"] is None or score < state["best"]["rank"]:
            state["best"] = entry
        persist()
        print(f"开发桌综合分 {1-score:.2%}，起点 {1-state['dev_base']:.2%}。", flush=True)
    if "reason" not in state:
        state["reason"] = reason
        save(state_file, state)
    games = state["games"]
    results = {}
    best = state["best"]
    if best is None:
        raise RuntimeError("当前版本未生成可验证的训练存档。")
    print(f"训练结束，正在用两个对手桌复测第 {best['batch']} 批。", flush=True)
    for i, (room, flags) in enumerate(ROOMS.items()):
        if pause_requested(folder):
            return
        seed = prefix + 110_000_000 + 100_000 * i
        base = evaluate(run, "models/base.json", seed, games, f"eval-{i}-base", flags)
        if pause_requested(folder):
            return
        candidate = evaluate(run, checkpoint(best["batch"]), seed, games, f"eval-{i}-candidate", flags)
        results[room] = compare(base, candidate)

    improved = best["rank"] < state["dev_base"] and all(
        row["gain"] > 0 and row["candidate"]["rejected"] == 0 and row["candidate"]["buy_misses"] == 0
        and row["candidate"]["eighth"] <= row["base"]["eighth"] + 0.01
        for row in results.values()
    ) and any(row["lo"] > 0 for row in results.values())
    improved = improved and all(
        sum(r["candidate"][k] - r["base"][k] for r in results.values()) >= 0
        for k in ("win", "top4")
    )
    for i,room in enumerate(ROOMS):
        rows=load(run / f"eval-{i}-candidate.json")
        for metric in ("searches","changes","alternatives","chains","cycles","late_swaps","interrupted"):
            results[room][metric]=sum(r[metric] for r in rows)
    write_summary(folder, run, state, results, improved)
    if improved and not state["test"]:
        save(folder / "current.json", {"model": str(run / checkpoint(best["batch"]))})
    state["done"] = True
    save(state_file, state)


def write_summary(folder, run, state, results, improved):
    best = state["best"]
    verdict = "通过，下一轮从候选存档开始" if improved else "保留本轮起始存档"
    if state["test"]:
        verdict = "流程测试，未更换正式存档"
    lines = [
        ("# 七席攻略陪练训练摘要" if SPECIALISTS else "# 第四阶段 · 经济循环与换怪训练摘要"), "",
        f"- 结果 {verdict}",
        f"- 训练 {(state['last'] - state['base_batch']) * 256:,} 局，用时约 {state['seconds'] / 60:.1f} 分钟。{state['reason']}。",
        f"- 起始存档 {state['source']}，候选第 {best['batch']} 批",
        f"- 开发桌综合分 {1-state['dev_base']:.2%} → {1-best['rank']:.2%}，吃鸡率和前四率各占一半",
        f"- 每桌 {state['games']:,} 个新开局。单怪身材取攻或血较大者。", "",
        "| 模拟对手 | 吃鸡率 | 前四率 | 第八率 | 第14回合最大单怪中位数 | 过千场数 |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    totals = state.get("totals", dict.fromkeys(ROUTE_METRICS, 0))
    details=[f"- 训练探索共比较 {totals['searches']} 次，完成连招 {totals['chains']} 次，其中过牌卖回 {totals['cycles']} 次，后期换怪 {totals['late_swaps']} 次，计划中断 {totals['interrupted']} 次。"]
    if state.get("missing_metrics"):
        details.append("- 部分存档由中断恢复，上述探索次数仅统计有完整记录的批次。")
    for room,r in results.items():
        details.append(f"- {room}独立复测共比较 {r['searches']} 次，改变首步 {r['changes']} 次，完成连招 {r['chains']} 次，其中过牌卖回 {r['cycles']} 次，后期换怪 {r['late_swaps']} 次，计划中断 {r['interrupted']} 次。")
    lines[3:3]=details
    for room, result in results.items():
        a, b = result["base"], result["candidate"]
        lines.append(f"| {room} | {a['win']:.2%} → {b['win']:.2%} | "
                     f"{a['top4']:.1%} → {b['top4']:.1%} | {a['eighth']:.1%} → {b['eighth']:.1%} | "
                     f"{a['r14_largest_median']} → {b['r14_largest_median']} | "
                     f"{a['r14_thousand']}/{a['r14_n']} → {b['r14_thousand']}/{b['r14_n']} |")
    for room, row in results.items():
        lines.append(f"- {room}综合分提升的约 95% 区间为 {row['lo']:.2%} 到 {row['hi']:.2%}，"
                     f"候选非法动作 {row['candidate']['rejected']} 次，连带买入失败 {row['candidate']['buy_misses']} 次。")
    lines.extend(["", "## 招募结束时全场攻血总和中位数", "", "仅统计活到对应回合的对局。", ""])
    for room, row in results.items():
        a,b = row["base"],row["candidate"]
        lines.append(f"- {room}，第10回合 {a['r10']} → {b['r10']}，第12回合 {a['r12']} → {b['r12']}，第14回合 {a['r14']} → {b['r14']}，吃鸡率 {a['win']:.2%} → {b['win']:.2%}")
    if SPECIALISTS:
        lines.extend(describe_seats(load(run / "eval-0-candidate.json")))
        lines.append("训练只更新主模型的路线评分参数。陪练使用固定存档，攻略规则不进入主模型。对照桌不使用攻略。")
    lines.extend(["", f"完整记录目录 {run.name}。以上均为本地模拟结果。"])
    content = "\n".join(lines) + "\n"
    report = content.encode("utf8")
    durable_write(run / "summary.md", report)
    durable_write(folder / "训练摘要.md", report)
    print(f"{verdict}。摘要已写入 {folder / '训练摘要.md'}。", flush=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--minutes", type=float, default=120)
    p.add_argument("--batch-step", type=int, default=8)
    p.add_argument("--blocks", type=int, default=0, help="0 uses the time limit")
    p.add_argument("--eval-games", type=int, default=2048)
    p.add_argument("--patience", type=int, default=0)
    p.add_argument("--test-mode", action="store_true")
    p.add_argument("--specialists", action="store_true")
    p.add_argument("--pause", action="store_true")
    p.add_argument("--shutdown-after", action="store_true", help="关机前完成训练、复测和存档")
    args = p.parse_args()
    if args.shutdown_after and (args.pause or args.test_mode):
        p.error("自动关机只适用于正式训练。")
    if not (0 < args.minutes <= 480 and 1 <= args.batch_step <= 64 and args.blocks >= 0
            and 2 <= args.eval_games <= 8192 and args.patience >= 0):
        p.error("训练时间或评测设置超出范围")
    folder = ROOT / ("economy-test" if args.test_mode else "economy-training")
    if args.specialists:
        configure_league()
        folder = ROOT / ("league-test" if args.test_mode else "league-training")
    if args.pause:
        request_pause(folder)
        return
    folder.mkdir(exist_ok=True)
    active = folder / "active.json"
    (ROOT / "local-training").mkdir(exist_ok=True)
    with lock(ROOT / "local-training"), lock(folder):
        (folder / "pause.flag").unlink(missing_ok=True)
        print(f"训练窗口可以最小化。需要暂停请双击桌面「{PAUSE_NAME}」。", flush=True)
        run = folder / load(active)["run"] if has_record(active) else None
        state = load(run / "state.json") if run else None
        if state is None or state["done"]:
            run, state = init(folder, args)
        else:
            if state.pop("restore_duration", False) or (state["last"] == state["base_batch"] and "reason" not in state):
                state["budget"] = args.minutes * 60
                save(run / "state.json", state)
            print(f"从第 {state['last']} 批继续，训练总时长 {state['budget']/60:g} 分钟。", flush=True)
        if args.shutdown_after:
            # Keep Windows awake for this process while allowing the display to turn off.
            if not ctypes.windll.kernel32.SetThreadExecutionState(0x80000000 | 0x00000001):
                raise RuntimeError("无法阻止 Windows 自动睡眠。")
            print("本次将在训练和复测成功结束、报告保存后关机。可以用暂停快捷方式提前结束。", flush=True)
        try:
            train(folder, run, state)
            if state["done"] and not state["test"]:
                if args.shutdown_after:
                    if not pause_requested(folder):
                        subprocess.run(["shutdown.exe", "/s", "/t", "0"], check=True)
                else:
                    try:
                        os.startfile(folder / "训练摘要.md")
                    except OSError:
                        subprocess.Popen(["notepad.exe", str(folder / "训练摘要.md")])
        except KeyboardInterrupt:
            print("已暂停。下次打开可以从已有存档继续。")
            raise SystemExit(130) from None
        finally:
            if args.shutdown_after:
                ctypes.windll.kernel32.SetThreadExecutionState(0x80000000)


if __name__ == "__main__":
    main()

