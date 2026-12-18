// Read-only bridge to the same branch evaluator used for training.
include!("sequence.rs");
use serde_json::Value;
use taverngym::state::{DeityState, HandCard, HeroPowerState, ShopSlot};
#[derive(Deserialize)]
struct Ability {
    eid: u32,
    id: String,
    cost: i32,
    targets: Vec<u32>,
    enabled: bool,
}
#[derive(Deserialize)]
struct God {
    id: String,
    threshold: u32,
    atk: i32,
    hp: i32,
}

#[derive(Deserialize)]
struct Visible {
    id: String,
    eid: u32,
    atk: Option<i32>,
    hp: Option<i32>,
    zone: String,
    #[serde(default)]
    pos: usize,

    #[serde(default)]
    buffs: Vec<String>,
    #[serde(default)]
    cost: Option<i32>,
    #[serde(default)]
    locked: bool,
}
#[derive(Deserialize)]
struct Snapshot {
    turn: u32,
    tier: u8,
    gold: i32,
    life: i32,
    price: i32,
    cards: Vec<Visible>,
    #[serde(default)]
    plan: bool,
    #[serde(default)]
    lost: bool,
    #[serde(default)]
    hero: Option<String>,
    #[serde(default)]
    deity: Option<God>,
    #[serde(default)]
    powers: Vec<Ability>,
    #[serde(default)]
    acts: Vec<Ability>,
    #[serde(default)]
    source: String,
    #[serde(default)]
    armor: i32,
    #[serde(default)]
    buy: Vec<u32>,
    #[serde(default)]
    sell: Vec<u32>,
    #[serde(default)]
    upgrade: bool,
    #[serde(default)]
    roll: bool,
    #[serde(default)]
    opponents: Vec<Vec<Visible>>,
    #[serde(default)]
    fundable: Vec<u32>,
    #[serde(default)]
    previous_target: Option<u32>,
}
impl Visible {
    fn minion(&self) -> Option<Minion> {
        let id = db().find(&self.id)?;
        if !db().get(id).is_minion() {
            return None;
        }
        let mut m = Minion::new(self.eid, id);
        m.atk = self.atk.unwrap_or(m.atk);
        m.hp = self.hp.unwrap_or(m.hp);
        m.max_hp = m.hp;
        for k in &self.buffs {
            m.kw.0 |= match k.as_str() {
                "DIVINE_SHIELD" => Kw::DIVINE_SHIELD,
                "TAUNT" => Kw::TAUNT,
                "REBORN" => Kw::REBORN,
                "WINDFURY" => Kw::WINDFURY,
                "VENOMOUS" => Kw::VENOMOUS,
                _ => Kw::NONE,
            }
            .0;
        }
        m.shield_hits = u8::from(m.kw.has(Kw::DIVINE_SHIELD));
        Some(m)
    }
}

fn item(c: &Visible) -> Option<Item> {
    let id = db().find(&c.id)?;
    if let Some(m) = c.minion() {
        Some(Item::Minion(m))
    } else if db().get(id).kind.is_spell() {
        Some(Item::Spell { card: id, data: 0 })
    } else {
        None
    }
}

fn setup(g: &mut Game, s: &Snapshot) {
    if let Some(d) = &s.deity
        && let Some(id) = db().find(&d.id)
    {
        g.deity = Some(id);
        g.cfg.deity_threshold = d.threshold;
        g.players[0].deity = Some(DeityState {
            card: id,
            atk: d.atk,
            hp: d.hp,
            golden: false,
            reborn: false,
        });
    } else {
        g.deity = None;
        g.players[0].deity = None;
    }
    let p = &mut g.players[0];
    p.hero = s.hero.as_ref().and_then(|id| db().find(id));
    p.powers.clear();
    for a in &s.powers {
        if let Some(id) = db().find(&a.id) {
            let mut h = HeroPowerState::new(id);
            h.cost_mod = a.cost - db().get(id).cost;
            if !a.enabled {
                h.cooldown = 1
            }
            p.powers.push(h);
        }
    }
    p.stats.lost_last = s.lost;
    for m in &mut p.board {
        if !s.acts.iter().any(|a| a.eid == m.eid && a.enabled) {
            m.activations = 1
        }
    }
}

fn fill(g: &mut Game, s: &Snapshot) -> bool {
    let p = &mut g.players[0];
    let mut complete = true;
    for c in &s.cards {
        if c.zone == "choice" {
            continue;
        }
        let Some(item) = item(c) else {
            complete = false;
            continue;
        };
        match c.zone.as_str() {
            "shop" => {
                let mut b = ShopSlot::new(c.eid, item);
                b.price = c.cost;
                p.shop.push(b)
            }
            "hand" => p.hand.push(HandCard {
                hid: c.eid,
                item,
                locked: u8::from(c.locked),
                link: 0,
                group: 0,
                group_left: 0,
                temporary: false,
                src: 0,
                combined: false,
                held: false,
                held_gold: 0,
                timewarp_scroll: false,
            }),
            "board" if matches!(item, Item::Minion(_)) => (),
            _ => complete = false,
        }
    }
    complete && p.shop.len() <= 7 && p.hand.len() <= 10 && p.board.len() <= 7
}

fn timewarp(g: &mut Game, net: &Model, s: &Snapshot) -> Option<u32> {
    let choices: Vec<_> = s.cards.iter().filter(|c| c.zone == "choice").collect();
    let options = choices
        .iter()
        .map(|c| Some((item(c)?, c.cost?)))
        .collect::<Option<Vec<_>>>()?;
    g.players[0].pending.push(Pending::Timewarp {
        options: options.clone(),
        chronum: s.gold,
        major: s.turn >= 9,
    });
    let Action::Choose(i) = timewarp_action(
        g,
        0,
        net,
        &options,
        s.gold,
        s.turn >= 9,
        3,
        &mut Rng::new(3752),
        &mut [],
        2,
    )?
    else {
        return None;
    };
    let c = choices.get(i)?;
    (c.cost? <= s.gold).then_some(c.eid)
}

include!("lookahead.rs");
// All buttons go through the same continuation evaluator. Accept a targeted
// action only when the client and engine agree on the target entity.

// The client replaces Vol'jin's power after target one. The engine instead
// exposes two consecutive Target continuations under one power.
fn second_target(mut g: Game, net: &Model, s: &Snapshot, a: &Ability) -> Option<Value> {
    let first = s.previous_target?;
    g.players[0].powers = vec![HeroPowerState::new(db().find("BG20_HERO_201p")?)];
    g.apply(0, Action::HeroPower(0)).ok()?;
    let choose_id = |g: &mut Game, e: u32| -> Option<()> {
        let Pending::Target { options, .. } = g.players[0].pending.last()? else {
            return None;
        };
        let i = options.iter().position(|&v| v == e)?;
        g.apply(0, Action::Choose(i)).ok()
    };
    choose_id(&mut g, first)?;
    let mut best = None;
    let mut tested = vec![];
    for &eid in &a.targets {
        if eid == first {
            continue;
        }
        let mut c = g.clone();
        if choose_id(&mut c, eid).is_none() {
            continue;
        }
        let mut sum = 0.;
        for (i, seed) in [3752, 7532, 2537].into_iter().enumerate() {
            sum += projected_score(project(c.clone(), net, s, seed, i, 12)?, s.life) / 3.;
        }
        tested.push(json!([a.eid, eid, sum]));
        if best.is_none_or(|(_, v)| sum > v) {
            best = Some((eid, sum))
        }
    }
    let (target, _) = best?;
    Some(
        json!({"steps":[["hero_power",a.eid]],"target":target,"tested":tested,"trials":tested,"cycle":false,"swap":false}),
    )
}
fn plan(mut g: Game, net: &Model, s: &Snapshot) -> Option<Value> {
    if let Some(a) = s
        .powers
        .iter()
        .find(|a| a.enabled && a.id == "BG20_HERO_201p2")
    {
        return second_target(g, net, s, a);
    }
    if !g.needs_action(0) {
        return None;
    }
    let mut mem = Memory {
        growth: 2,
        ..Default::default()
    };
    let mut rng = Rng::new(3752 + u64::from(g.turn));
    let base = choose(&mut g, 0, net, 3, &mut rng, &mut [], &mut mem);
    let p = &g.players[0];
    let mut choices = vec![];
    let mut ordinary = if s.turn >= 5 {
        routes(&g, 0, net, base, 2)
    } else {
        vec![single(base)]
    };
    if s.turn >= 5 {
        for (j, h) in p.hand.iter().enumerate() {
            if h.locked != 0 || !matches!(h.item, Item::Minion(_)) {
                continue;
            }
            if p.board.len() < 7 {
                ordinary.push(single(Action::Play {
                    hand: j,
                    pos: p.board.len(),
                }));
            } else if let Some(weak) = p
                .board
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.golden && s.sell.contains(&m.eid))
                .min_by(|(i, a), (j, b)| {
                    encode(net, &g, 0, a, *i, true)
                        .z
                        .total_cmp(&encode(net, &g, 0, b, *j, true).z)
                })
                .map(|(_, m)| m)
            {
                let mut r = Route {
                    swap: true,
                    ..Default::default()
                };
                r.steps.push_back(Intent::Sell(weak.eid, weak.card));
                r.steps.push_back(Intent::Play(h.item.card(), Some(h.hid)));
                ordinary.push(r);
            }
        }
        for (j, b) in p.shop.iter().enumerate() {
            if !s.buy.contains(&b.sid) || !matches!(b.item, Item::Minion(_)) || p.board.len() == 7 {
                continue;
            }
            ordinary.push(single(Action::Buy(j)));
        }
        if s.upgrade {
            ordinary.push(single(Action::Upgrade))
        }
        if s.roll && !p.shop.is_empty() {
            ordinary.push(single(Action::Refresh))
        }
    }
    for (i, r) in ordinary.into_iter().enumerate() {
        let ok = r.steps.iter().all(|v| match v {
            Intent::Single(a) => match *a {
                Action::Buy(j) => s.buy.contains(&p.shop[j].sid),
                Action::Play { hand, .. } => {
                    matches!(p.hand[hand].item, Item::Minion(_))
                        && s.cards
                            .iter()
                            .any(|c| c.eid == p.hand[hand].hid && !c.locked)
                }
                Action::Refresh => s.roll,
                Action::Upgrade => s.upgrade,
                _ => false,
            },
            Intent::Buy(e, _) => s.buy.contains(e),
            Intent::Sell(e, _) => {
                s.sell.contains(e) && p.board.iter().any(|m| m.eid == *e && !m.golden)
            }
            _ => true,
        });
        if ok {
            choices.push((r, i == 0, None, None))
        }
    }
    for (a, act) in s
        .acts
        .iter()
        .filter_map(|a| {
            Some((
                a,
                Action::Activate(p.board.iter().position(|m| m.eid == a.eid)?),
            ))
        })
        .chain(s.powers.iter().filter_map(|a| {
            Some((
                a,
                Action::HeroPower(
                    p.powers
                        .iter()
                        .position(|h| Some(h.card) == db().find(&a.id))?,
                ),
            ))
        }))
    {
        if !a.enabled
            || a.cost > s.gold
            || !g.legal_mask(0).get(act.encode()).copied().unwrap_or(false)
        {
            continue;
        }
        if let Action::Activate(i) = act
            && script(p.board[i].card)
                .and_then(|x| x.activate)
                .map(|x| x.0)
                != Some(a.cost)
        {
            continue;
        }
        let mut probe = g.clone();
        if probe.apply(0, act).is_err() {
            continue;
        }
        if let Some(Pending::Target { options, .. }) = probe.players[0].pending.last() {
            for &e in &a.targets {
                if options.contains(&e) {
                    choices.push((single(act), act == base, Some(e), Some(a.eid)))
                }
            }
        } else if a.targets.is_empty() {
            choices.push((single(act), act == base, None, Some(a.eid)))
        }
    }
    let before = board_metrics(&g, 0);
    let mut ranked = vec![];
    let mut tested = vec![];
    let mut trials = vec![];
    let normal = choices.into_iter().map(|(r, b, t, src)| (r, b, t, src, 0));
    let extra = transactions(&g, net, s)
        .into_iter()
        .map(|(r, cash)| (r, false, None, None, cash));
    for (route, is_base, target, source, funded) in normal.chain(extra) {
        let mut totals = [0.; 4];
        let mut n = 0;
        for (idx, seed) in [3752, 7532, 2537].into_iter().enumerate() {
            let seed = seed + u64::from(g.turn);
            let outcome = std::panic::catch_unwind(|| {
                let (x, after) = simulate(
                    &g,
                    0,
                    net,
                    &mem,
                    route.clone(),
                    is_base,
                    seed,
                    before,
                    target,
                )?;
                let learned = 0.35 * x[0]
                    + x.iter()
                        .zip(&net.theta[plan_start()..])
                        .map(|(v, w)| v * w)
                        .sum::<f32>();
                let [now, later, outcome] = project(after, net, s, seed, idx, 0)?;
                Some([now, later, outcome, learned])
            });
            if let Ok(Some(vals)) = outcome {
                for (a, b) in totals.iter_mut().zip(vals) {
                    *a += b
                }
                n += 1;
            }
        }
        if n == 3 {
            let [now, later, result, learned] = totals.map(|x| x / n as f32);
            // A marginal estimate should not displace a reusable ability or
            // force an irreversible sale before the purchase is confirmed.
            let mut risk = if funded > 0 { 0.10 } else { 0. };
            if let Some(Intent::Sell(_, card)) = route.steps.front()
                && (script(*card).is_some_and(|sc| sc.activate.is_some())
                    || growth_bonus(&g, 0, *card, 2, true) > 0.)
            {
                risk += 0.14;
            }
            let z = -risk
                + projected_score([now, later, result], s.life)
                + 0.25 * learned.clamp(-2., 2.);
            if let Some(e) = source {
                tested.push(json!([e, target, z]))
            }
            let mut probe = route.clone();
            let first = probe.next(&g, 0);
            trials.push(json!({"risk":risk,"first":format!("{:?}",first),"target":target,"cash":funded,"now":now,"next":later,"combat":result,"learned":learned,"score":z}));
            ranked.push((z, route, target, source, funded));
        }
    }
    // If selling is the only proposal, compare it to keeping the board.
    if !ranked.is_empty()
        && ranked
            .iter()
            .all(|x| matches!(x.1.steps.front(), Some(Intent::Sell(..))))
    {
        let mut keep = 0.;
        for (idx, seed) in [3752, 7532, 2537].into_iter().enumerate() {
            let v = project(g.clone(), net, s, seed + u64::from(g.turn), idx, 0)?;
            keep += projected_score(v, s.life) / 3.;
        }
        ranked.retain(|x| x.0 > keep + 0.05);
    }
    let (winning_score, route, target, source, funded) =
        ranked.into_iter().max_by(|x, y| x.0.total_cmp(&y.0))?;
    let p = &g.players[0];
    let mut steps = vec![];
    let mut bought = None;
    let mut played = None;
    for i in route.steps {
        let (op, eid) = match i {
            Intent::Buy(e, _) => {
                bought = Some(e);
                ("buy", e)
            }
            Intent::Sell(e, _) => ("sell", e),
            Intent::Play(_, h) => {
                played = h.or(bought);
                ("play_card", played?)
            }
            Intent::Recycle(_) => ("sell", played?),
            Intent::Single(a) => match a {
                Action::Buy(i) => ("buy", p.shop.get(i)?.sid),
                Action::Play { hand, .. } => ("play_card", p.hand.get(hand)?.hid),
                Action::Activate(_) => ("activate", source?),
                Action::HeroPower(_) => ("hero_power", source?),
                Action::Upgrade => ("upgrade", 0),
                Action::Refresh => ("refresh", 0),
                // Selling requires an identified replacement or a confirmed cycle.
                _ => return None,
            },
        };
        steps.push(json!([op, eid]));
    }
    Some(
        json!({"steps":steps,"score":winning_score,"trials":trials,"funded":funded,"target":target,"tested":tested,"cycle":route.cycle,"swap":route.swap}),
    )
}

fn score_live(template: &Game, model: &Model, mut s: Snapshot) -> Value {
    let mut game = template.clone();
    game.turn = s.turn;
    game.phase = taverngym::engine::Phase::Recruit;
    s.cards.sort_by_key(|c| c.pos);
    game.next_eid = game
        .next_eid
        .max(1 + s.cards.iter().map(|c| c.eid).max().unwrap_or(0));
    let p = &mut game.players[0];
    p.board.clear();
    p.shop.clear();
    p.hand.clear();
    p.hero = None;
    p.pending.clear();
    p.ended_turn = false;
    p.tier = s.tier;
    p.gold = s.gold;
    p.health = (s.life - s.armor).max(1);
    p.armor = s.armor;
    p.upgrade_cost = s.price;
    for c in &s.cards {
        if c.zone == "board"
            && let Some(m) = c.minion()
        {
            p.board.push(m)
        }
    }
    setup(&mut game, &s);
    let complete = fill(&mut game, &s);
    let mut scores = vec![];
    for c in &s.cards {
        if let Some(m) = c.minion() {
            let own = c.zone == "board";
            let mut o = encode(model, &game, 0, &m, 0, own);
            o.z += growth_bonus(&game, 0, m.card, 2, own);
            scores.push(json!([c.eid, o.z, m.atk, m.hp, o.x[9] > 0.]));
        }
    }
    let pref = s.price <= 3 || s.turn > 2 * u32::from(s.tier);
    let up = upgrade_option(model, &game, 0, pref).z + growth_level(&game, 0, 2);
    let tw = if s.source == "BG34_BlackMarket" {
        std::panic::catch_unwind(|| timewarp(&mut game.clone(), model, &s))
            .ok()
            .flatten()
    } else {
        None
    };
    let projection = if complete && !s.source.is_empty() {
        std::panic::catch_unwind(|| discover(&game, model, &s))
            .ok()
            .flatten()
    } else {
        None
    };
    let route = if s.plan && complete && s.tier <= 6 {
        std::panic::catch_unwind(|| plan(game, model, &s))
            .ok()
            .flatten()
    } else {
        None
    };
    json!({"scores":scores,"up":up,"route":route,"tw":tw,"complete":complete,"projection":projection})
}

fn main() {
    use std::io::{self, BufRead, Write};
    let model = Model::load(&std::env::args().nth(1).unwrap());
    assert!(model.theta[plan_start()..].iter().any(|v| *v != 0.));
    let game = Game::new(1, RulesConfig::default());
    GUARD.set(()).unwrap();
    TW.set(()).unwrap();
    let mut meta = serde_json::Map::new();
    for d in db().iter() {
        meta.insert(d.id.clone(),json!({"dbf":d.dbf,"name":d.name_zh,"text":d.text_zh,"race":d.races.0,"tier":d.tier,
        "kind":format!("{:?}",d.kind),"cost":d.cost,"act":script(d.cid).and_then(|s|s.activate).map(|v|v.0),
        "dr":d.mech.has(Mech::DEATHRATTLE),"bc":d.mech.has(Mech::BATTLECRY)}));
    }
    println!("{}", json!({"batch":model.batch,"cards":meta}));
    io::stdout().flush().unwrap();
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let out = std::panic::catch_unwind(|| {
            serde_json::from_str(&line)
                .ok()
                .map(|s| score_live(&game, &model, s))
        })
        .ok()
        .flatten();
        println!("{}", json!(out));
        io::stdout().flush().unwrap();
    }
}
