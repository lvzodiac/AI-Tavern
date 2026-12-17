use serde_json::json;
use std::thread;
use std::time::Instant;
use taverngym::{
    Action, Game, RulesConfig, bot,
    state::{Item, Minion, Pending},
    types::Kw,
};

// The bot proposes an action. We rescore minion swaps, purchases and attack order
// using only visible minions, hand and shop. No access to future randomness.
fn score(m: &Minion, w: i64) -> i64 {
    let a = i64::from(m.atk.max(0));
    let h = i64::from(m.hp.max(1));
    let mut v = a + h + 2 * i64::from(m.tier);
    if m.has(Kw::DIVINE_SHIELD) {
        v += w * (a + 4) / 3;
    }
    if m.has(Kw::VENOMOUS) {
        v += w * 6;
    }
    if m.has(Kw::REBORN) {
        v += w * 3;
    }
    if m.has(Kw::WINDFURY) {
        v += w * a / 6;
    }
    if m.has(Kw::RESILIENT) {
        v += w * h / 8;
    }
    if m.golden {
        v += 5;
    }
    v
}
fn decide(g: &mut Game, p: usize, policy: usize) -> Action {
    let a = bot::choose_action(g, p);
    let s = &g.players[p];
    if policy == 0 || !s.pending.is_empty() || s.actions_this_turn >= 45 {
        return a;
    }
    if !matches!(
        a,
        Action::EndTurn | Action::Buy(_) | Action::Sell(_) | Action::Refresh | Action::Upgrade
    ) {
        return a;
    }
    let legal = g.legal_mask(p);
    let ok = |b: Action| legal[b.encode()];
    let w = [1, 3, 6][(policy - 1) % 3];
    let gap = [0, 5][((policy - 1) / 3) % 2];
    let early = (policy - 1) / 6 == 1;
    if early && ok(Action::Upgrade) && g.turn >= 2 && g.turn >= 2 * u32::from(s.tier) && s.tier <= 4
    {
        return Action::Upgrade;
    }
    if matches!(a, Action::Upgrade) {
        return a;
    }
    let weakest = s
        .board
        .iter()
        .enumerate()
        .filter(|(i, _)| ok(Action::Sell(*i)))
        .min_by_key(|(_, m)| score(m, w));
    let full = s.board.len() >= g.cfg.board_size;
    if full
        && let Some((i, weak)) = weakest
        && s.hand
            .iter()
            .any(|x| matches!(&x.item,Item::Minion(m) if score(m,w)>score(weak,w)+gap))
    {
        return Action::Sell(i);
    }
    let best = s
        .shop
        .iter()
        .enumerate()
        .filter_map(|(i, x)| {
            let Item::Minion(m) = &x.item else {
                return None;
            };
            if !ok(Action::Buy(i)) {
                return None;
            }
            let copies = s
                .board
                .iter()
                .filter(|b| !b.golden && b.card == m.card)
                .count()
                + s.hand.iter().filter(|b| b.item.card() == m.card).count();
            Some((
                i,
                score(m, w)
                    + match copies {
                        0 => 0,
                        1 => 4,
                        _ => 30,
                    },
                copies,
            ))
        })
        .max_by_key(|(_, v, _)| *v);
    if let Some((i, v, copies)) = best {
        if !full || copies >= 2 {
            return Action::Buy(i);
        }
        if let Some((j, weak)) = weakest
            && v > score(weak, w) + gap
            && s.gold >= g.minion_price(p)
        {
            return Action::Sell(j);
        }
    }
    if full
        && (matches!(a, Action::Sell(_))
            || matches!(a,Action::Buy(i) if matches!(&s.shop[i].item,Item::Minion(_))))
    {
        if ok(Action::Refresh) && s.gold > 3 {
            return Action::Refresh;
        }
        if ok(Action::EndTurn) {
            return Action::EndTurn;
        }
    }
    if a == Action::EndTurn && s.board.len() > 1 {
        let key = |m: &Minion| (m.has(Kw::WINDFURY), m.atk);
        if let Some(i) = (1..s.board.len()).find(|&i| key(&s.board[i]) > key(&s.board[i - 1])) {
            let mv = Action::Move { from: i, to: i - 1 };
            if ok(mv) {
                return mv;
            }
        }
    }
    a
}
fn play(seed: u64, policy: usize) -> [usize; 6] {
    let p = (seed % 8) as usize;
    let mut g = Game::new(seed, RulesConfig::default());
    let (mut actions, mut rejected, mut visits) = (0, 0, 0);
    for _ in 0..1000 {
        if g.is_over() || g.stopped_reason.is_some() {
            break;
        }
        let mut progress = false;
        for j in 0..8 {
            if !g.needs_action(j) {
                continue;
            }
            if j != p {
                progress |= bot::play_turn(&mut g, j);
                continue;
            }
            let t = g.turn;
            for _ in 0..200 {
                if !g.needs_action(p) || g.turn != t {
                    break;
                }
                if g.auto_claim_buddy(p) {
                    continue;
                }
                if matches!(g.players[p].pending.last(), Some(Pending::Timewarp { .. })) {
                    if t == 6 {
                        visits |= 1
                    } else if t == 9 {
                        visits |= 2
                    }
                }
                let a = decide(&mut g, p, policy);
                actions += 1;
                if g.apply(p, a).is_err() {
                    rejected += 1;
                    let fallback = if g.players[p].pending.is_empty() {
                        Action::EndTurn
                    } else {
                        Action::Choose(0)
                    };
                    if g.apply(p, fallback).is_err() {
                        break;
                    }
                }
                progress = true;
                if g.players[p].ended_turn || !g.players[p].alive {
                    break;
                }
            }
        }
        if !progress {
            break;
        }
    }
    assert!(
        g.is_over() && g.stopped_reason.is_none(),
        "incomplete game {seed} policy {policy}"
    );
    let place = g.players[p].placement as usize;
    assert!((1..=8).contains(&place));
    [
        seed as usize,
        place,
        g.turn as usize,
        actions,
        rejected,
        visits,
    ]
}
fn batch(start: u64, n: usize, pol: usize, workers: usize) -> Vec<[usize; 6]> {
    let handles: Vec<_> = (0..workers)
        .map(|j| {
            thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(move || {
                    (j..n)
                        .step_by(workers)
                        .map(|i| play(start + i as u64, pol))
                        .collect::<Vec<_>>()
                })
                .unwrap()
        })
        .collect();
    let mut rows: Vec<_> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    rows.sort_by_key(|r| r[0]);
    rows
}
fn mean(rows: &[[usize; 6]]) -> f64 {
    rows.iter().map(|r| r[1]).sum::<usize>() as f64 / rows.len() as f64
}
fn main() {
    let cfg = RulesConfig::default();
    assert_eq!(taverngym::GAME_VERSION, "37.2.2.260263");
    assert_eq!(taverngym::SERVER_RULES_VERSION, "37.2.2");
    assert!(
        cfg.timewarp_enabled
            && cfg.timewarp_turns == [6, 9]
            && cfg.lesser_trinket_turn == u32::MAX
            && cfg.greater_trinket_turn == u32::MAX
            && cfg.dark_gift_unlock_turn == u32::MAX
    );
    let small = std::env::args().any(|s| s == "--quick");
    let (n, m) = if small { (16, 64) } else { (384, 2048) };
    let workers = 6;
    let now = Instant::now();
    let mut fit = vec![];
    let mut best = (0, f64::MAX);
    for policy in 0..=12 {
        let r = batch(10000, n, policy, workers);
        let v = mean(&r);
        println!("search {policy} {v:.4}");
        if v < best.1 {
            best = (policy, v)
        }
        fit.push(v);
    }
    let mut results = vec![];
    for policy in [0, best.0] {
        let t = Instant::now();
        let r = batch(500000, m, policy, workers);
        let speed = m as f64 / t.elapsed().as_secs_f64();
        let stats = json!({"policy":policy,"mean":mean(&r),"first":r.iter().filter(|x|x[1]==1).count(),"top4":r.iter().filter(|x|x[1]<=4).count(),"rejected":r.iter().map(|x|x[4]).sum::<usize>(),"games_per_sec":speed});
        println!("{stats}");
        assert_eq!(batch(500000, 16, policy, 1), r[..16]);
        results.push(json!({"summary":stats,"games":r}));
    }
    let out = json!({"patch":taverngym::GAME_VERSION,"workers":workers,"fit_start":10000,"fit_n":n,"fit_mean":fit,"test_n":m,"columns":["seed","place","turns","decisions","rejected","timewarp_bits"],"test":results,"seconds":now.elapsed().as_secs_f64()});
    std::fs::write(
        if small { "quick.json" } else { "arena.json" },
        out.to_string(),
    )
    .unwrap()
}
