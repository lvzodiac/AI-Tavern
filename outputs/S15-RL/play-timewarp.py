import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description="在本地打一局酒馆战棋")
    parser.add_argument("--seed", type=int)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent
    seed = args.seed if args.seed is not None else 10_000_000 + time.time_ns() % 1_000_000_000
    subprocess.run(
        [str(root / "ranker_eval.exe"), "trace", "models/timewarp-peer-b0368.json", str(seed),
         "--trained-rivals", "--upgrade", "--guard", "--timewarp"],
        cwd=root, check=True,
    )
    raw = root / f"trace-{seed}.json"
    data = json.loads(raw.read_text(encoding="utf8"))
    game, log = data["game"], data["log"]
    hero = next((x["hero"] for x in log if x["hero"]), "未知英雄")
    lines = ["# 最近一场酒馆战棋模拟", "",
             f"{hero}最终第 {game['place']} 名。七个对手均使用训练过的时空扭曲选择。", ""]
    turn = None
    for row in log:
        if row["turn"] != turn:
            turn = row["turn"]
            lines.extend(["", f"## 第 {turn} 回合 · {row['tier']} 本 · {row['life']} 血甲", ""])
        lines.append(f"- {row['gold']} 金币 · {row['action']}")
        if row["board"]:
            lines.append("  场上有 " + "、".join(
                f"{name} {atk}/{hp}" + ("（金）" if golden else "")
                for name, atk, hp, golden in row["board"]
            ))
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf8", suffix=".md",
                                     dir=root, delete=False) as handle:
        handle.write("\n".join(lines) + "\n")
    Path(handle.name).replace(root / "最近一局.md")
    raw.unlink()
    print(f"{hero}这一局最终第 {game['place']} 名。可以查看「最近一局.md」。")


if __name__ == "__main__":
    main()
