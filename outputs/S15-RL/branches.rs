// A route binds to entities. Shop/hand/board indices are resolved again after each effect.
use std::collections::VecDeque;
use taverngym::{cards::CardId, script::script};

#[derive(Clone)]
enum Intent {
    Single(Action),
    Buy(u32, CardId),
    Sell(u32, CardId),
    Play(CardId, Option<u32>),
    Recycle(CardId),
}

#[derive(Clone, Default)]
struct Route {
    steps: VecDeque<Intent>,
    old_hand: Vec<u32>,
    old_board: Vec<u32>,
    swap: bool,
    cycle: bool,
}

impl Route {
    fn next(&mut self, g: &Game, p: usize) -> Option<Action> {
        let s = &g.players[p];
        if s.hand_page != 0 || !s.pending.is_empty() {
            return None;
        }
        let action = match self.steps.pop_front()? {
            Intent::Single(a) => a,
            Intent::Buy(id, card) => Action::Buy(
                s.shop
                    .iter()
                    .position(|b| b.sid == id && b.item.card() == card)?,
            ),
            Intent::Sell(id, card) => {
                // Never clear a space if a triple or other effect already removed the intended replacement.
                if let Some(Intent::Play(c, id)) = self.steps.front() {
                    let h = self.hand_index(g, p, *c, *id)?;
                    if s.hand[h].locked != 0 || s.board.len() != g.cfg.board_size {
                        return None;
                    }
                }
                Action::Sell(s.board.iter().position(|m| m.eid == id && m.card == card)?)
            }
            Intent::Play(card, id) => {
                let hand = self.hand_index(g, p, card, id)?;
                self.old_board = s.board.iter().map(|m| m.eid).collect();
                let pos = if matches!(s.hand[hand].item, Item::Minion(_)) {
                    s.board.len()
                } else {
                    0
                };
                if pos >= taverngym::actions::N_POS {
                    return None;
                }
                Action::Play { hand, pos }
            }
            Intent::Recycle(card) => {
                let mut targets = s.board.iter().enumerate().filter(|(_, m)| {
                    m.card == card && !m.golden && !self.old_board.contains(&m.eid)
                });
                let i = targets.next()?.0;
                if targets.next().is_some() {
                    return None;
                }
                Action::Sell(i)
            }
        };
        g.legal_mask(p)
            .get(action.encode())
            .copied()
            .unwrap_or(false)
            .then_some(action)
    }

    fn hand_index(&self, g: &Game, p: usize, card: CardId, id: Option<u32>) -> Option<usize> {
        let mut found = g.players[p]
            .hand
            .iter()
            .take(taverngym::actions::N_HAND)
            .enumerate()
            .filter(|(_, h)| {
                h.item.card() == card && id.map_or(!self.old_hand.contains(&h.hid), |v| h.hid == v)
            });
        let i = found.next()?.0;
        found.next().is_none().then_some(i)
    }
}

fn single(a: Action) -> Route {
    Route {
        steps: VecDeque::from([Intent::Single(a)]),
        ..Default::default()
    }
}

fn trade_source(card: CardId) -> bool {
    script(card).is_some_and(|s| s.on_sell.is_some()) || db().get(card).mech.has(Mech::BATTLECRY)
}

fn routes(g: &Game, p: usize, net: &Model, base: Action, style: u8) -> Vec<Route> {
    let s = &g.players[p];
    let mask = g.legal_mask(p);
    let legal = |a: Action| mask.get(a.encode()).copied().unwrap_or(false);
    let mut result = vec![single(base)];
    let specialized = trained_specialist(style);
    let growth = if specialized { style } else { 2 };
    let full = s.board.len() == g.cfg.board_size;
    let mut sellers: Vec<_> = s
        .board
        .iter()
        .enumerate()
        .filter(|(i, _)| legal(Action::Sell(*i)))
        .map(|(i, m)| {
            let keep = encode(net, g, p, m, i, true).z + growth_bonus(g, p, m.card, growth, true);
            (m, keep)
        })
        .collect();
    sellers.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut options = vec![];
    for (i, b) in s
        .shop
        .iter()
        .enumerate()
        .filter(|(i, _)| legal(Action::Buy(*i)))
    {
        let card = b.item.card();
        let Item::Minion(m) = &b.item else { continue };
        let eval = encode(net, g, p, m, i, false);
        if eval.x[9] > 0. {
            continue;
        } // Let the base policy resolve immediate triples.
        let value = eval.z + growth_bonus(g, p, card, growth, false);
        options.push((card, Some(b.sid), None, value));
    }
    for h in s
        .hand
        .iter()
        .take(taverngym::actions::N_HAND)
        .filter(|h| h.locked == 0)
    {
        if let Item::Minion(m) = &h.item {
            options.push((
                m.card,
                None,
                Some(h.hid),
                encode(net, g, p, m, 0, false).z + growth_bonus(g, p, m.card, growth, false),
            ));
        }
    }
    options.sort_by(|a, b| b.3.total_cmp(&a.3));
    let mut plan = |index: usize, cycle: bool, seller: usize| {
        let (card, sid, hid, _) = options[index];
        let mut route = Route {
            cycle,
            swap: full,
            ..Default::default()
        };
        if let Some(id) = sid {
            route.steps.push_back(Intent::Buy(id, card));
            route.old_hand = s.hand.iter().map(|h| h.hid).collect();
        }
        if full {
            let Some((m, _)) = sellers.get(seller) else {
                return;
            };
            route.steps.push_back(Intent::Sell(m.eid, m.card));
        }
        route.steps.push_back(Intent::Play(card, hid));
        if cycle {
            route.steps.push_back(Intent::Recycle(card));
        }
        result.push(route);
    };
    // Reserve a place for an economy route even when the shop's highest-rated card is different.
    let trade = options
        .iter()
        .position(|x| s.stats.lost_last && engine_id(x.0) == "BG24_018")
        .or_else(|| {
            options
                .iter()
                .position(|x| script(x.0).is_some_and(|s| s.on_sell.is_some()))
        })
        .or_else(|| options.iter().position(|x| trade_source(x.0)));
    if let Some(i) = trade {
        plan(i, true, 0);
    }
    #[cfg(specialist_league)]
    if specialized && let Some(i) = options.iter().position(|(card, sid, _, _)| {
        !is_core(*card, (style as usize - 10) % 10)
            && specialist_cycle_card(g,p,style,*card,*sid)
    }) && Some(i) != trade {
        plan(i, true, 0);
    }
    if !options.is_empty() {
        plan(0, false, 0);
        if full && g.turn >= 9 {
            plan(0, false, 1);
        }
        if options.len() > 1 {
            let other = options
                .iter()
                .position(|x| x.1.is_none() != options[0].1.is_none())
                .unwrap_or(1);
            plan(other, false, 0);
        }
    }
    // If a sale can fund the next purchase, test the whole sale/buy/play route.
    // The shop entity is checked again after the sale.
    if specialized && full && s.hand.len() < g.cfg.hand_size {
        if let Some((seller, _)) = sellers.first() {
            let mut affordable: Vec<_> = s.shop.iter().filter_map(|b| {
                let Item::Minion(m) = &b.item else { return None; };
                let k = s.shop.iter().position(|x| x.sid == b.sid)?;
                let (price, _, _) = g.slot_price(p, k)?;
                if legal(Action::Buy(k)) || price > s.gold + 1 || price <= s.gold { return None; }
                let value = encode(net, g, p, m, k, false).z + growth_bonus(g,p,m.card,growth,false);
                Some((b.sid, m.card, value))
            }).collect();
            affordable.sort_by(|a,b| b.2.total_cmp(&a.2));
            if let Some((sid, card, _)) = affordable.first() {
                result.push(Route {
                    steps: VecDeque::from([Intent::Sell(seller.eid, seller.card),
                        Intent::Buy(*sid,*card), Intent::Play(*card,None)]),
                    old_hand: s.hand.iter().map(|h|h.hid).collect(),
                    swap:true, ..Default::default()
                });
            }
        }
    }
    #[cfg(specialist_league)]
    if effects(style).is_some() {
        effect_routes(g,p,base,&mut result);
        for a in [Action::Upgrade,Action::Refresh] {
            if a != base && legal(a) { result.push(single(a)); }
        }
        return result;
    }
    for a in (0..s.board.len())
        .map(Action::Activate)
        .chain([Action::Upgrade, Action::Refresh])
    {
        if result.len() >= 6 {
            break;
        }
        if a != base && legal(a) {
            result.push(single(a));
        }
    }
    result
}

fn board_metrics(g: &Game, p: usize) -> [f32; 4] {
    let s = &g.players[p];
    let mut out = [0.; 4];
    for m in &s.board {
        let power = (m.atk.max(0) as f32 + m.hp.max(0) as f32).sqrt();
        out[0] += power;
        out[1] += f32::from(m.has(Kw::DIVINE_SHIELD))
            + f32::from(m.has(Kw::REBORN))
            + f32::from(m.has(Kw::VENOMOUS));
        let (tribe, value) = engine_profile(engine_id(m.card));
        if value > 0. {
            out[2] += value
                * s.board
                    .iter()
                    .filter(|b| b.eid != m.eid && tribe.intersects(b.races))
                    .count() as f32;
        }
        out[3] = out[3].max(power);
    }
    out
}

fn simulate(
    g: &Game,
    p: usize,
    net: &Model,
    mem: &Memory,
    mut route: Route,
    base: bool,
    seed: u64,
    before: [f32; 4],
    first_target: Option<u32>,
) -> Option<([f32; PLAN], Game)> {
    let mut copy = g.clone();
    copy.rng = Rng::new(seed);
    let mut policy_rng = Rng::new(seed ^ 0x928357);
    let mut memory = mem.clone();
    if !base {
        memory.buy = None;
    }
    let mut activated = 0.;
    let mut earned = 0.;
    let mut first = None;
    for _ in 0..8 {
        if copy.turn != g.turn || !copy.needs_action(p) {
            break;
        }
        if copy.auto_claim_buddy(p) {
            continue;
        }
        let next = if !route.steps.is_empty() && copy.players[p].pending.is_empty() {
            route.next(&copy, p)?
        } else {
            choose(&mut copy, p, net, 3, &mut policy_rng, &mut [], &mut memory)
        };
        let initial = first.is_none();
        first.get_or_insert(next);
        if next == Action::EndTurn {
            break;
        }
        let gold = copy.players[p].gold;
        copy.apply(p, next).ok()?;
        if initial && let Some(eid) = first_target {
            let Pending::Target {options, ..} = copy.players[p].pending.last()? else { return None };
            let idx = options.iter().position(|&id| id == eid)?;
            copy.apply(p, Action::Choose(idx)).ok()?;
        }
        earned += (copy.players[p].gold - gold).max(0) as f32;
        activated += f32::from(matches!(next, Action::Activate(_)));
    }
    if !route.steps.is_empty()
        || copy.turn != g.turn
        || memory.bad > mem.bad
        || !copy.players[p].alive
    {
        return None;
    }
    let s = &g.players[p];
    let end = &copy.players[p];
    let metrics = board_metrics(&copy, p);
    let power = (metrics[0] - before[0]) / 8.;
    let gold = (end.gold - s.gold) as f32 / 4.;
    let level = end.tier as f32 - s.tier as f32;
    let low = f32::from(s.health + s.armor <= 15);
    let late = f32::from(g.turn >= 9);
    let swap = f32::from(route.swap);
    let cycle = f32::from(route.cycle);
    let plays = (end.stats.cards_played - s.stats.cards_played) as f32 / 3.;
    let links = (metrics[2] - before[2]) / 5.;
    let cash =
        (end.gold_next_turn - s.gold_next_turn + end.free_refreshes - s.free_refreshes) as f32 / 3.;
    let health = (end.health + end.armor - s.health - s.armor) as f32 / 5.;
    let slots = end.board.len() as f32 - s.board.len() as f32;
    let hand = (end.hand.len() as f32 - s.hand.len() as f32) / 3.;
    let mut x = [
        f32::from(base),
        swap,
        cycle,
        activated,
        power,
        gold,
        level,
        hand,
        slots,
        plays,
        earned / 4.,
        cash,
        links,
        (metrics[1] - before[1]) / 2.,
        (metrics[3] - before[3]) / 4.,
        health,
        (end.stats.battlecries_triggered - s.stats.battlecries_triggered) as f32 / 2.,
        (end.stats.spells_cast - s.stats.spells_cast) as f32 / 2.,
        (end.stats.golden_played - s.stats.golden_played) as f32,
        f32::from(!end.pending.is_empty()),
        power * low,
        health * low,
        level * low,
        slots * low,
        power * late,
        links * late,
        swap * late,
        cycle * late,
        cycle * gold,
        plays * links,
        f32::from(matches!(first, Some(Action::Refresh))),
        f32::from(matches!(first, Some(Action::Upgrade))),
    ];
    for v in &mut x {
        *v = v.clamp(-2., 2.);
    }
    Some((x,copy))
}

fn branch_choice(
    g: &Game,
    p: usize,
    net: &Model,
    base: Action,
    mem: &Memory,
    train: bool,
    rng: &mut Rng,
    grad: &mut [f32],
) -> Option<(Route, bool)> {
    let candidates = routes(g, p, net, base, mem.growth);
    if candidates.len() < 2 {
        return None;
    }
    let seed = rng.next_u64();
    let before = board_metrics(g, p);
    let mut scored = Vec::new();
    for (i, route) in candidates.into_iter().enumerate() {
        let Some((x, outcome)) = simulate(g, p, net, mem, route.clone(), i == 0, seed, before, None) else {
            if i == 0 {
                return None;
            }
            continue;
        };
        let score = 0.35 * x[0]
            + x.iter()
                .zip(&net.theta[plan_start()..])
                .map(|(v, w)| v * w)
                .sum::<f32>();
        #[cfg(specialist_league)]
        let score = score + if trained_specialist(mem.growth) {
            specialist_route_value(g, &outcome, p, mem.growth, &x)
        } else { 0. };
        #[cfg(not(specialist_league))]
        let _ = outcome;
        scored.push((route, x, score));
    }
    if scored.len() < 2 {
        return None;
    }
    let best = scored
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.2.total_cmp(&b.1.2))?
        .0;
    let mut pick = best;
    // Keep most decisions greedy. Only sampled moves contribute policy gradients.
    if train && random(rng) < 0.22 {
        let weights: Vec<_> = scored
            .iter()
            .map(|r| (r.2 - scored[best].2).exp())
            .collect();
        let total = weights.iter().sum::<f32>();
        let mut draw = random(rng) * total;
        pick = weights
            .iter()
            .position(|w| {
                draw -= w;
                draw <= 0.
            })
            .unwrap_or(best);
        for (i, (_, x, _)) in scored.iter().enumerate() {
            let delta = f32::from(i == pick) - weights[i] / total;
            for (d, v) in grad[plan_start()..].iter_mut().zip(x) {
                *d += delta * v;
            }
        }
    }
    Some((scored.swap_remove(pick).0, pick != 0))
}
