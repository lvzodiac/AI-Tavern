import json, subprocess, time
from pathlib import Path

def main():
    root = Path(__file__).resolve().parent
    seed = 10_000_000 + time.time_ns() % 1_000_000_000
    subprocess.run([str(root/'ranker_guard.exe'), 'trace', 'models/guard-b0232.json', str(seed), '--league', '--upgrade', '--guard'], cwd=root, check=True)
    raw = root / f'trace-{seed}.json'
    data = json.loads(raw.read_text(encoding='utf8'))
    raw.unlink()
    game, log = data['game'], data['log']
    hero = next((x['hero'] for x in log if x['hero']), '未知英雄')
    lines = ['# 最近一场酒馆战棋模拟', '', f'{hero}，最终第 {game["place"]} 名。面对七个历史版本。', '']
    turn = None
    for row in log:
        if row['turn'] != turn:
            turn = row['turn']
            lines.extend(['',f'## 第 {turn} 回合 · {row["tier"]} 本 · {row["life"]} 血甲',''])
        lines.append(f'- {row["gold"]} 金币 · {row["action"]}')
        if row['board']:
            lines.append('  场上有 '+ '、'.join(f'{n} {a}/{h}'+('（金）' if g else '') for n,a,h,g in row['board']))
    (root/'最近一局.md').write_text('\n'.join(lines)+'\n',encoding='utf8')
    print(f'{hero}这一局最终第 {game["place"]} 名。可以查看「最近一局.md」。')

if __name__ == '__main__':
    main()
