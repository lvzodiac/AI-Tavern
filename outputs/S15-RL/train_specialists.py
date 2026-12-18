"""Train the seven guide opponents independently, with paired games and frozen peers."""
import argparse
import ctypes
import json
import math
import os
from pathlib import Path
import random
import secrets
import shutil
import statistics
import subprocess
import time

from train_sequence import (
    ROOT, SEATS, RIVALS, COMMON, lock, load, save, durable_write,
    pause_requested, request_pause, has_record,
)

EXE = ROOT / "specialist-coach.exe"
PRIMARY = (4, 9, 2, 8, 6, 1, 3)
DEFAULT = {"core": 1.2, "link": 1.1, "retain": 0.6, "pivot": 1.2,
           "level": 0.8, "economy": 1.8, "search": 1.0}
BOUNDS = {"core": (0.5, 2.8), "link": (0.3, 2.8), "retain": (0., 2.),
          "pivot": (0.3, 2.5), "level": (0., 2.5),
          "economy": (0.7, 3.), "search": (0.25, 2.5)}
FLAGS = (*COMMON, "--growth-rivals=1", "--specialists", "--audit-lineups")
EFFECTS = {"scaling": 1.2, "fuel": 0.9, "recycle": 0.65, "trigger": 1.,
           "reserve": 0.65, "tempo": 0.7}


def linked(seat, board):
    """Observable, deliberately modest formation tests; no reward for a tribe alone."""
    ids = {m["id"] for m in board}
    def has(*cards):
        return bool(ids.intersection(cards))
    if seat == 0:
        return has("BG37_019") and sum(
            m["shield"] or m["id"] in ("BG37_182", "BG37_018", "BG_TTN_401") for m in board
        ) >= 3
    if seat == 1:
        return has("BG36_109", "BG36_097", "BG36_106") and has("BG37_052", "BG37_512", "BG36_099")
    if seat == 2:
        return has("BG24_003", "BG37_012", "BG32_822") and has(
            "BG26_ICC_901", "BG31_301", "BG27_005", "BG33_825", "BG37_Giant_306")
    if seat == 3:
        return has("BG30_129", "BG30_124") and has(
            "BG34_694", "BG25_354", "BG28_300", "BG37_871", "BG28_309", "BGS_078", "BG37_051")
    if seat == 4:
        return has("BG37_033", "BG33_826", "BG25_032", "BG34_Giant_327", "BG26_810") and has(
            "BG33_823", "BG33_825", "BG33_821", "BG33_820", "BG27_005")
    if seat == 5:
        return has("BG32_892", "BG26_523") and has("BG26_174", "BG32_873")
    keywords = {k for m in board for k in ("shield", "venom", "reborn", "windfury") if m[k]}
    return has("BG37_883", "BG37_888") and (len(keywords) >= 3 or has("BG37_034", "BG37_035"))


def score(seat, lineup):
    board = lineup["board"]
    place = lineup["place"]
    available = bool(lineup["lobby_races"] & (1 << PRIMARY[seat]))
    formation = available and linked(seat, board)
    largest = max((max(m["atk"], m["hp"]) for m in board), default=0)
    total = sum(max(0, m["atk"]) + max(0, m["hp"]) for m in board)
    activity = lineup["effects"]["activity"]
    reused = activity["reused_turns"]
    t12, t14 = activity["turn12"], activity["turn14"]
    # Fixed-turn growth separates early scaling from simply surviving a long game.
    growth = 0.5 * min(1., t12 / 1600) + 0.5 * min(1., t14 / 3200)
    cycles = min(1., reused / 4) * min(1., activity["gains"] / 1500)
    value = (0.30 * (place == 1) + 0.30 * (place <= 4) + 0.05 * (8-place)/7
             + 0.06 * formation + 0.08 * growth + 0.06 * cycles
             + 0.10 * min(1., total / 4500) + 0.05 * min(1., largest / 1000))
    return (value, place, int(available), int(formation), largest, total, reused, t12, t14,
            activity["gains"])


def collect(rows, seat):
    records = []
    for row in rows:
        match = [x for x in row["lineups"] if x["seat"] == seat]
        if len(match) != 1:
            raise ValueError("缺少或重复的陪练席位")
        records.append(score(seat, match[0]))
    return records


def metrics(records):
    n = len(records)
    available = sum(r[2] for r in records)
    winners = [r for r in records if r[1] == 1]
    return {
        "games": n, "eligible": available, "linked": sum(r[3] for r in records),
        "formation": sum(r[3] for r in records) / max(1, available),
        "score": statistics.mean(r[0] for r in records),
        "rank": statistics.mean(r[1] for r in records),
        "win": len(winners) / n, "top4": sum(r[1] <= 4 for r in records) / n,
        "eighth": sum(r[1] == 8 for r in records) / n,
        "thousand": sum(r[4] >= 1000 for r in records) / n,
        "win_largest": statistics.median(r[4] for r in winners) if winners else 0,
        "win_total": statistics.median(r[5] for r in winners) if winners else 0,
        "reuse": statistics.mean(r[6] for r in records),
        "t12": statistics.mean(r[7] for r in records),
        "t14": statistics.mean(r[8] for r in records),
        "gains": statistics.mean(r[9] for r in records),
        "upper": statistics.quantiles([r[5] for r in records],n=10,method="inclusive")[-1],
    }


def compare(before, after):
    base, candidate = metrics(before), metrics(after)
    differences = [b[0] - a[0] for a, b in zip(before, after, strict=True)]
    gain = statistics.mean(differences)
    margin = 1.96 * statistics.stdev(differences) / math.sqrt(len(differences))
    return {"before": base, "after": candidate, "gain": gain, "lo": gain-margin, "hi": gain+margin}


def example(rows, seat):
    winners = [(r["seed"], x) for r in rows for x in r["lineups"]
               if x["seat"] == seat and x["place"] == 1]
    if not winners:
        return None
    formed = [(s,x) for s,x in winners if linked(seat,x["board"])]
    seed, lineup = max(formed or winners, key=lambda pair: sum(
        m["atk"]+m["hp"] for m in pair[1]["board"]))
    return {"seed":seed,"turn":lineup["turn"],"linked":bool(formed),
            "board":[f"{'金' if m['golden'] else ''}{m['name']} {m['atk']}/{m['hp']}"
                     for m in lineup["board"]]}


def evaluate(run, profiles, seed, games, keep=None):
    config = run / "evaluation-profiles.json"
    output = run / "evaluation.json"
    durable_write(config, json.dumps(profiles, ensure_ascii=False).encode("utf8"))
    command = [str(EXE), "eval", "models/growth-b3752.json", str(seed), str(games),
               str(output), *FLAGS, f"--specialist-profiles={config}"]
    for attempt in range(2):
        output.unlink(missing_ok=True)
        completed = subprocess.run(command, cwd=run, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        with (run / "run.log").open("a", encoding="utf8") as log:
            log.write(completed.stdout.decode("utf8", errors="replace"))
            log.write(f"seed={seed} games={games} exit={completed.returncode}\n")
        if completed.returncode == 0:
            break
        if attempt or completed.returncode not in (3221225501, 3221226356, 3221225477,
                                                    -1073741795, -1073740940, -1073741819):
            raise RuntimeError(f"陪练模拟退出码 {completed.returncode}，存档已保留，请查看 run.log")
    rows = load(output)
    if len(rows) != games or any(
        r["seed"] != seed+i or r["rejected"] or len(r["lineups"]) != 8
        or sorted(x["place"] for x in r["lineups"]) != list(range(1,9))
        for i, r in enumerate(rows)
    ):
        raise ValueError("评测不完整或包含非法动作")
    if keep:
        output.replace(run / keep)
    else:
        output.unlink()
    return rows


def mutate(current, rng):
    candidate = dict(current or DEFAULT)
    effects = dict(candidate.get("effects", EFFECTS))
    candidate["effects"] = effects
    for key in rng.sample(list(effects), rng.randint(1, 3)):
        effects[key] = round(min(3., max(0., effects[key] + rng.gauss(0, 0.55))), 3)
    for key in rng.sample(list(BOUNDS), rng.randint(0, 1)):
        lo, hi = BOUNDS[key]
        candidate[key] = round(min(hi, max(lo, candidate[key] + rng.gauss(0, (hi-lo)*0.22))), 3)
    return candidate


def start(folder, args):
    best = folder / "best_profiles.json"
    profiles = load(best)["profiles"] if has_record(best) else [None]*7
    session = secrets.randbits(28)
    run = folder / f"run-{time.strftime('%Y%m%d-%H%M%S')}-{session:08x}"
    (run / "models").mkdir(parents=True)
    for name in ["growth-b3752.json", *[f"timewarp-b{x:04d}.json" for x in RIVALS]]:
        shutil.copyfile(ROOT / "models" / name, run / "models" / name)
    state = {"seed": (session+1)<<28, "last": 0, "seconds": 0., "budget": args.minutes*60,
             "profiles": profiles, "baseline": list(profiles), "history": [], "final": {}, "done": False,
             "test": args.test_mode}
    save(run / "state.json", state)
    save(folder / "active.json", {"run": run.name})
    return run, state


def accept(a, b):
    # Both seed sets must favour the candidate. Prevent improvements obtained
    # through a sharp drop in survival or an indiscriminate collecting strategy.
    before, after = b["before"], b["after"]
    stronger = (after["upper"] > before["upper"] * 1.03
                or after["t14"] > before["t14"] * 1.04
                or (after["reuse"] > before["reuse"] and after["gains"] > before["gains"] * 1.03))
    return (stronger and a["gain"] > 0.004 and b["gain"] > 0.004
            and after["win"] + after["top4"] >= before["win"] + before["top4"]
            and b["after"]["top4"] >= b["before"]["top4"] - 0.035
            and b["after"]["win"] >= b["before"]["win"] - 0.025
            and b["after"]["formation"] >= b["before"]["formation"] - 0.025
            and b["after"]["eighth"] <= b["before"]["eighth"] + 0.035)


def independent_pass(result):
    a,b = result["before"],result["after"]
    return (result["lo"] > 0 and b["formation"] > a["formation"]
            and b["win"] >= a["win"] and b["top4"] >= a["top4"]
            and (b["thousand"] > a["thousand"] or b["win_total"] > a["win_total"]))


def retain_candidate(result):
    """Keep experimental progress only when independent rank and growth agree."""
    a, b = result["before"], result["after"]
    return (result["gain"] > 0 and b["win"] + b["top4"] >= a["win"] + a["top4"]
            and b["win"] >= a["win"] - 0.01 and b["top4"] >= a["top4"] - 0.01
            and b["formation"] >= a["formation"] - 0.02
            and (b["upper"] > a["upper"] or b["t14"] > a["t14"]))


def report(folder, run, state):
    lines = ["# 七个攻略陪练独立训练报告", "",
             f"- 完成尝试 {state['last']} 次，累计训练时间 {state['seconds']/60:.1f} 分钟",
             f"- 本轮有新候选通过筛选的席位数 {len({h['seat'] for h in state['history'] if h['accepted']})}/7",
             "- 主模型固定为3752。每次只试一个陪练，其余六个陪练在配对中完全一致。",
             "- 策略系数通过两批不同开局筛选。排名优先，开放种族的关键联动与阵容成长作为辅助奖励。",
             "", "|陪练|尝试|通过候选|当前策略|", "|---|---:|---:|---|"]
    for i, label in enumerate(SEATS):
        trials = [x for x in state["history"] if x["seat"]==i]
        changed = any(x["accepted"] for x in trials)
        lines.append(f"|{label}|{len(trials)}|{sum(x['accepted'] for x in trials)}|{'已调整' if changed else '沿用起点'}|")
    lines += ["", "## 独立终盘复测", "",
              "每个改进陪练单独替换进本轮起始桌。以下联动率以开放对应种族的对局为分母。",
              "单怪身材取攻击、生命较大者。全场身材为攻击与生命之和。联动判定为关键组件共存，需结合实际终盘例子。",
              "", "|陪练|开放局数|吃鸡率|前四率|联动率|过千局率|吃鸡最大单怪中位数|吃鸡全场攻血中位数|独立提升|",
              "|---|---:|---|---|---|---|---|---|---|"]
    for i, label in enumerate(SEATS):
        result = state["final"].get(str(i))
        if result is None:
            continue
        a,b = result["before"],result["after"]
        def change(k):
            return f"{a[k]:.1%} → {b[k]:.1%}"
        verdict = "有证据" if independent_pass(result) else "尚待验证"
        lines.append(f"|{label}|{a['eligible']}|{change('win')}|{change('top4')}|{change('formation')}|{change('thousand')}|{a['win_largest']:g} → {b['win_largest']:g}|{a['win_total']:g} → {b['win_total']:g}|{verdict}|")
    lines += ["", "独立复测配对综合分提升及近似95%区间"]
    for i,label in enumerate(SEATS):
        result = state["final"].get(str(i))
        if result:
            lines.append(f"- {label} {result['gain']:+.2%}，区间 {result['lo']:+.2%} 到 {result['hi']:+.2%}。")
    if "baseline" in state:
        lines += ["", "## 资源循环与成长", "",
                  "核心在场时，获得金币或额外手牌后继续消费或出牌，且留场随从有净成长，计为一个循环回合。该指标是近似值。",
                  "第12和14回合统计全样本平均攻血，已淘汰记零。终盘第90百分位反映高上限对局。",
                  "", "|席位|场均循环回合|场均留场成长|第12回合|第14回合|终盘第90百分位|",
                  "|---|---|---|---|---|---|"]
        for i,label in enumerate(SEATS):
            result = state["final"].get(str(i))
            if result:
                cells = [f"{result['before'][k]:.2f} → {result['after'][k]:.2f}"
                         for k in ("reuse","gains","t12","t14","upper")]
                lines.append("|" + "|".join([label,*cells]) + "|")
    if "table" in state["final"]:
        lines += ["", "## 七席一起上桌的结果", "",
                  "|陪练|吃鸡率|前四率|开放局联动率|过千局率|吃鸡最大单怪中位数|",
                  "|---|---|---|---|---|---:|"]
        for i, result in enumerate(state["final"]["table"]):
            a,b=result["before"],result["after"]
            lines.append(f"|{SEATS[i]}|{a['win']:.1%} → {b['win']:.1%}|{a['top4']:.1%} → {b['top4']:.1%}|{a['formation']:.1%} → {b['formation']:.1%}|{a['thousand']:.1%} → {b['thousand']:.1%}|{a['win_largest']:g} → {b['win_largest']:g}|")
        if "baseline" in state:
            selected = [SEATS[i] for i in range(7) if retain_candidate(state["final"][str(i)])]
            lines += ["", "整桌使用全部候选。下次训练只沿用独立复测中综合分提高、排名达标且成长改善的候选。",
                      "下轮沿用新策略的席位为" + ("、".join(selected) if selected else "零，全部沿用起点") + "。"]
    lines += ["", "## 各席独立复测的吃鸡样例", ""]
    for i, label in enumerate(SEATS):
        sample = state["final"].get(str(i),{}).get("example")
        if sample:
            tag = "有指定联动" if sample["linked"] else "未发现指定联动"
            lines.append(f"- **{label}**，{sample['turn']}回合，{tag}，种子 {sample['seed']}。"+
                         "、".join(sample["board"]))
    lines += ["", "只有终盘联动和强度明显提升后，才考虑把新陪练接入主模型训练。当前策略与主模型保持隔离。",
              "完整策略系数和试验结果保存在本次 state.json，独立复测可查同目录的完整终盘 JSON。", f"本次目录 {run.name}。"]
    data = ("\n".join(lines)+"\n").encode("utf8")
    durable_write(run/"summary.md",data)
    durable_write(folder/"陪练训练摘要.md",data)


def train(folder, run, state, args):
    started = time.monotonic()
    spent = state["seconds"]
    dev_games, val_games, final_games = (24,32,48) if state["test"] else (192,384,1024)
    def persist():
        state["seconds"] = spent + time.monotonic() - started
        save(run/"state.json",state)
        report(folder,run,state)

    while not state.get("training_finished"):
        if pause_requested(folder):
            return
        if state["last"] and (state["seconds"] >= state["budget"] or
                              args.trials and state["last"] >= args.trials):
            state["training_finished"] = True
            persist()
            break
        trial = state["last"]
        i = trial % 7
        seed = state["seed"] + trial*4096
        rng = random.Random(seed)
        incumbent = state["profiles"]
        proposed = list(incumbent)
        proposed[i] = mutate(incumbent[i], rng)
        print(f"第{trial+1}次尝试 · {SEATS[i]} · 配对开发评测", flush=True)
        base = collect(evaluate(run,incumbent,seed,dev_games),i)
        candidate = collect(evaluate(run,proposed,seed,dev_games),i)
        dev = compare(base,candidate)
        validation = None
        accepted = False
        if dev["gain"] > 0.004:
            print(f"开发综合分 {dev['gain']:+.2%}，正在独立复测。", flush=True)
            base = collect(evaluate(run,incumbent,seed+1024,val_games),i)
            candidate = collect(evaluate(run,proposed,seed+1024,val_games),i)
            validation = compare(base,candidate)
            accepted = accept(dev,validation)
        if accepted:
            state["profiles"] = proposed
        state["history"].append({"seat":i,"profile":proposed[i],"dev":dev,
                                 "validation":validation,"accepted":accepted})
        state["last"] += 1
        persist()
        print(f"{'保留新策略' if accepted else '保留原策略'}，已保存第{state['last']}次尝试，累计 {state['seconds']/60:.1f} 分钟。",flush=True)
    seed = state["seed"] + 200_000_000
    if pause_requested(folder):
        return
    base_file = run/"final-baseline.json"
    starting = state.get("baseline", [None]*7)
    baseline = load(base_file) if base_file.exists() else evaluate(run,starting,seed,final_games,base_file.name)
    for i in range(7):
        if pause_requested(folder):
            return
        if str(i) in state["final"]:
            continue
        print(f"最终独立终盘复测 · {SEATS[i]}",flush=True)
        individual = list(starting)
        individual[i] = state["profiles"][i]
        base = collect(baseline,i)
        if individual[i] == starting[i]:
            after = base
            new_rows = baseline
        else:
            new_rows = evaluate(run,individual,seed,final_games,f"final-seat-{i}.json")
            after = collect(new_rows,i)
        state["final"][str(i)] = compare(base,after)
        state["final"][str(i)]["example"] = example(new_rows,i)
        persist()
    if pause_requested(folder):
        return
    if "table" not in state["final"]:
        final = evaluate(run,state["profiles"],seed,final_games,"final-seven.json")
        state["final"]["table"] = [compare(collect(baseline,i),collect(final,i)) for i in range(7)]
    if not state["test"] and "baseline" in state:
        retained = [state["profiles"][i] if retain_candidate(state["final"][str(i)])
                    else starting[i] for i in range(7)]
        save(folder/"best_profiles.json",{"profiles":retained})
    state["done"] = True
    persist()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--minutes", type=float, default=120)
    parser.add_argument("--trials", type=int, default=0)
    parser.add_argument("--pause", action="store_true")
    parser.add_argument("--shutdown-after", action="store_true")
    parser.add_argument("--test-mode", action="store_true")
    args = parser.parse_args()
    if not 0 < args.minutes <= 480 or args.trials < 0 or args.shutdown_after and (args.pause or args.test_mode):
        parser.error("无效训练设置")
    folder = ROOT / ("specialist-test" if args.test_mode else "specialist-training")
    if args.pause:
        request_pause(folder)
        return
    if not EXE.exists():
        raise FileNotFoundError(EXE)
    folder.mkdir(exist_ok=True)
    (ROOT/"local-training").mkdir(exist_ok=True)
    with lock(ROOT/"local-training"), lock(folder):
        (folder/"pause.flag").unlink(missing_ok=True)
        active = folder/"active.json"
        run = folder/load(active)["run"] if has_record(active) else None
        state = load(run/"state.json") if run else None
        if state is None or state["done"]:
            run,state = start(folder,args)
        report(folder,run,state)
        print(f"七席陪练独立训练，目标 {state['budget']/60:g} 分钟，最终复测另计。",flush=True)
        if not ctypes.windll.kernel32.SetThreadExecutionState(0x80000001):
            raise RuntimeError("无法阻止 Windows 自动睡眠")
        try:
            train(folder,run,state,args)
            if state["done"] and not state["test"]:
                if args.shutdown_after and not pause_requested(folder):
                    subprocess.run(["shutdown.exe","/s","/t","0"],check=True)
                elif not args.shutdown_after:
                    os.startfile(folder/"陪练训练摘要.md")
        finally:
            ctypes.windll.kernel32.SetThreadExecutionState(0x80000000)


if __name__ == "__main__":
    main()
