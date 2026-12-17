// Estimates use visible previous opponents, not the actual next opponent or future rolls.
// Carry real end-of-turn effects, combat deaths, new shops, cooldowns and discoveries
// forward through one more recruit. Re-seed both phases for comparable random draws.
fn finish_recruit(g: &mut Game, net: &Model, seed: u64, limit: usize) -> Option<()> {
    let mut rng = Rng::new(seed);
    let mut mem = Memory {
        growth: 2,
        ..Default::default()
    };
    for _ in 0..limit {
        if !g.needs_action(0) {
            break;
        }
        let a = choose(g, 0, net, 3, &mut rng, &mut [], &mut mem);
        if a == Action::EndTurn {
            break;
        }
        g.apply(0, a).ok()?;
    }
    for _ in 0..8 {
        if g.players[0].pending.is_empty() {
            break;
        }
        let a = choose(g, 0, net, 3, &mut rng, &mut [], &mut mem);
        g.apply(0, a).ok()?;
    }
    if !g.players[0].ended_turn {
        g.end_turn(0).ok()?
    }
    Some(())
}
fn value(g: &Game) -> f32 {
    let p = &g.players[0];
    let m = board_metrics(g, 0);
    // Diminishing returns on stats; skills, purchases and cycling have no
    // intrinsic reward. Unspent gold is not carried across the turn boundary.
    1.6 * m[0].ln_1p()
        + 0.12 * m[1]
        + 0.09 * m[2].ln_1p()
        + 0.15 * p.tier as f32
        + 0.06 * p.hand.len().min(6) as f32
        + 0.08 * p.gold_next_turn.clamp(0, 5) as f32
}
fn project(
    mut g: Game,
    net: &Model,
    s: &Snapshot,
    seed: u64,
    idx: usize,
    remaining: usize,
) -> Option<[f32; 3]> {
    finish_recruit(&mut g, net, seed, remaining)?;
    if g.players[0].health <= 0 {
        return Some([-10., 0., -1.]);
    }
    let mut now = value(&g);
    let mut result = 0.;
    if !s.opponents.is_empty() {
        let foe = &s.opponents[idx % s.opponents.len()];
        if let Some(mut board) = foe.iter().map(|c| c.minion()).collect::<Option<Vec<_>>>()
            && !board.is_empty()
            && board.len() <= 7
        {
            for m in &mut board {
                m.eid = g.next_eid;
                g.next_eid += 1;
            }
            g.rng = Rng::new(seed ^ 0x8713);
            let out = g.simulate_combat(0, None, Some((board, s.tier)));
            if !out.truncated {
                result = match out.winner {
                    0 => 1.,
                    1 => -1.,
                    _ => 0.,
                };
                g.apply_combat_result(0, None, out);
                now += 0.45 * result;
                if g.players[0].health <= 0 {
                    return Some([now - 3., 0., result]);
                }
            }
        }
    }
    // Do not let a branch draw extra simulated income this turn by
    // skipping the end phase or by retaining a previous shop.
    g.rng = Rng::new(seed ^ 0xdab1);
    g.start_turn();
    if g.turn != s.turn + 1 {
        return None;
    }
    finish_recruit(&mut g, net, seed ^ 0x51a0, 18)?;
    let future = if g.players[0].health <= 0 {
        0.
    } else {
        value(&g)
    };
    Some([now, future, result])
}
fn projected_score(x: [f32; 3], life: i32) -> f32 {
    let discount = if life <= 15 { 0.48 } else { 0.94 };
    x[0] + discount * x[1]
}
fn discover(g: &Game, net: &Model, s: &Snapshot) -> Option<Value> {
    if s.source.is_empty() || s.source == "BG34_BlackMarket" {
        return None;
    }
    let src = db().find(&s.source)?;
    let mut rows = vec![];
    for c in s.cards.iter().filter(|c| c.zone == "choice") {
        let mut total = 0.;
        for (i, seed) in [3752, 7532, 2537].into_iter().enumerate() {
            let mut copy = g.clone();
            copy.rng = Rng::new(seed);
            let pick = item(c)?;
            copy.with_recruit(0, |ctx| ctx.take_discover_pick(0, src, pick));
            let v = project(copy, net, s, seed, i, 16)?;
            total += projected_score(v, s.life);
        }
        rows.push(json!([c.eid, total / 3.]));
    }
    Some(json!(rows))
}

// Generate sell -> buy -> play only after validating the whole transaction
// on a fork. The real client must confirm both downstream steps again.
fn transactions(g: &Game, net: &Model, s: &Snapshot) -> Vec<(Route, i32)> {
    let p = &g.players[0];
    if p.hand.len() >= 10 || p.board.is_empty() {
        return vec![];
    }
    let mut proposals = vec![];
    for (j, old) in p.board.iter().enumerate() {
        if !s.sell.contains(&old.eid) || old.golden {
            continue;
        }
        let mut copy = g.clone();
        if copy.apply(0, Action::Sell(j)).is_err() || !copy.players[0].pending.is_empty() {
            continue;
        }
        let cash = copy.players[0].gold;
        let keep = encode(net, g, 0, old, j, true).z + growth_bonus(g, 0, old.card, 2, true);
        for (k, b) in p.shop.iter().enumerate() {
            let Item::Minion(m) = &b.item else { continue };
            if s.buy.contains(&b.sid) || !s.fundable.contains(&b.sid) {
                continue;
            }
            let Some((cost, false, _)) = g.slot_price(0, k) else {
                continue;
            };
            if cost <= p.gold || cash < cost {
                continue;
            }
            let mut r = Route {
                swap: true,
                old_hand: p.hand.iter().map(|h| h.hid).collect(),
                ..Default::default()
            };
            r.steps.push_back(Intent::Sell(old.eid, old.card));
            r.steps.push_back(Intent::Buy(b.sid, m.card));
            r.steps.push_back(Intent::Play(m.card, None));
            let value =
                encode(net, g, 0, m, k, false).z + growth_bonus(g, 0, m.card, 2, false) - keep;
            proposals.push((value, r, cash));
        }
    }
    proposals.sort_by(|a, b| b.0.total_cmp(&a.0));
    proposals
        .into_iter()
        .take(6)
        .map(|(_, r, c)| (r, c))
        .collect()
}
