// Read-only bridge to the same branch evaluator used for training.
include!("sequence.rs");
use serde_json::Value;
use taverngym::state::{HandCard, ShopSlot};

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
        for k in &self.buffs {
            m.kw.0 |= match k.as_str() {
                "DIVINE_SHIELD" => Kw::DIVINE_SHIELD,
                "REBORN" => Kw::REBORN,
                "WINDFURY" => Kw::WINDFURY,
                "VENOMOUS" => Kw::VENOMOUS,
                _ => Kw::NONE,
            }
            .0;
        }
        Some(m)
    }
}

fn plan(mut g: Game, net: &Model, s: &Snapshot) -> Option<Value> {
    let p = &mut g.players[0];
    p.stats.lost_last = s.lost;
    for c in &s.cards {
        let id = db().find(&c.id)?;
        let item = if let Some(m) = c.minion() {
            Item::Minion(m)
        } else if db().get(id).kind.is_spell() {
            Item::Spell { card: id, data: 0 }
        } else {
            return None;
        };
        match c.zone.as_str() {
            "shop" => p.shop.push(ShopSlot::new(c.eid, item)),
            "hand" => p.hand.push(HandCard {
                hid: c.eid,
                item,
                locked: 0,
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
            "board" if db().get(id).is_minion() => (),
            _ => return None,
        }
    }
    if p.shop.len() > 7 || p.hand.len() > 10 || p.board.len() > 7 || !g.needs_action(0) {
        return None;
    }
    let mut mem = Memory {
        growth: 2,
        ..Default::default()
    };
    let mut rng = Rng::new(3752 + u64::from(g.turn));
    let base = choose(&mut g, 0, net, 3, &mut rng, &mut [], &mut mem);
    let (route, _) = branch_choice(&g, 0, net, base, &mem, false, &mut rng, &mut [])?;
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
                Action::Upgrade => ("upgrade", 0),
                Action::Refresh => ("refresh", 0),
                // Selling requires an identified replacement or a confirmed cycle.
                _ => return None,
            },
        };
        steps.push(json!([op, eid]));
    }
    Some(json!({"steps":steps,"cycle":route.cycle,"swap":route.swap}))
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
    p.health = s.life;
    p.armor = 0;
    p.upgrade_cost = s.price;
    for c in &s.cards {
        if c.zone == "board"
            && let Some(m) = c.minion()
        {
            p.board.push(m)
        }
    }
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
    let route = if s.plan && s.turn >= 5 && s.tier <= 6 {
        std::panic::catch_unwind(|| plan(game, model, &s))
            .ok()
            .flatten()
    } else {
        None
    };
    json!({"scores":scores,"up":up,"route":route})
}

fn main() {
    use std::io::{self, BufRead, Write};
    let model = Model::load(&std::env::args().nth(1).unwrap());
    assert!(model.theta[plan_start()..].iter().any(|v| *v != 0.));
    let game = Game::new(1, RulesConfig::default());
    println!("{}", json!({"batch":model.batch}));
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
