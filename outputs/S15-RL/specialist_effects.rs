use taverngym::state::Player;

#[derive(Clone, serde::Deserialize)]
struct EffectProfile {
    scaling: f32,
    fuel: f32,
    recycle: f32,
    trigger: f32,
    reserve: f32,
    tempo: f32,
}

impl EffectProfile {
    fn validate(&self) {
        assert!(
            [
                self.scaling,
                self.fuel,
                self.recycle,
                self.trigger,
                self.reserve,
                self.tempo
            ]
            .iter()
            .all(|v| v.is_finite() && (0.0..=4.0).contains(v))
        );
    }
}

fn effects(style: u8) -> Option<&'static EffectProfile> {
    if style < 10 {
        return None;
    }
    profile((style as usize - 10) / 10)?.effects.as_ref()
}

#[derive(Default, Copy, Clone, Serialize)]
struct EffectActivity {
    powered_turns: u32,
    reused_turns: u32,
    gains: i64,
    turn12: i64,
    turn14: i64,
}

fn effect_audit(pl: &Player, activity: EffectActivity) -> serde_json::Value {
    json!({"activity":activity, "magnetized":pl.stats.magnetized,
           "discarded":pl.stats.cards_discarded, "spells":pl.stats.tavern_spells_cast,
           "sales":pl.stats.minions_sold, "spent":pl.stats.gold_spent_total})
}

fn permanent(m: &Minion) -> i64 {
    i64::from(m.atk) + i64::from(m.hp) - i64::from(m.temp_atk) - i64::from(m.temp_hp)
}

// Only count growth on the same surviving entities, excluding temporary buffs.
fn retained_growth(old: &[Minion], new: &[Minion]) -> i64 {
    new.iter()
        .filter_map(|m| {
            old.iter()
                .find(|b| b.eid == m.eid && b.card == m.card)
                .map(|b| permanent(m) - permanent(b))
        })
        .sum::<i64>()
        .max(0)
}

fn engine_present(board: &[Minion], tribe_id: usize) -> bool {
    board.iter().any(|m| is_core(m.card, tribe_id))
}

fn scaling_value(pl: &Player) -> i64 {
    let s = &pl.stats;
    i64::from(s.tavern_atk)
        + i64::from(s.tavern_hp)
        + i64::from(s.tavern_elemental_atk)
        + i64::from(s.tavern_elemental_hp)
        + i64::from(s.undead_atk)
        + i64::from(s.undead_hp)
        + pl.deity
            .as_ref()
            .map_or(0, |d| i64::from(d.atk) + i64::from(d.hp))
}

fn effect_value(old: &Player, new: &Player, i: usize, cfg: &EffectProfile) -> f32 {
    let delta = retained_growth(&old.board, &new.board);
    let scaling = (scaling_value(new) - scaling_value(old)).max(0);
    let spent = new.stats.gold_spent_total - old.stats.gold_spent_total;
    let sold = new.stats.minions_sold - old.stats.minions_sold;
    let earned = (new.gold - old.gold + spent - sold).max(0);
    let cards = new.hand.len() as i32 - old.hand.len() as i32 + new.stats.cards_played
        - old.stats.cards_played
        + new.stats.cards_discarded
        - old.stats.cards_discarded
        - (new.stats.cards_bought - old.stats.cards_bought);
    let keywords = |pl: &Player| {
        pl.board
            .iter()
            .fold(0, |mask, m| mask | m.bonus_kw.0)
            .count_ones() as i32
    };
    let events = match i {
        4 => new.stats.magnetized - old.stats.magnetized,
        9 => new.stats.cards_discarded - old.stats.cards_discarded,
        3 => {
            new.stats.elementals_played - old.stats.elementals_played
                + 2 * (keywords(new) - keywords(old))
        }
        8 => new.stats.undead_atk - old.stats.undead_atk,
        1 | 2 | 6 => new.stats.tavern_spells_cast - old.stats.tavern_spells_cast,
        _ => 0,
    };
    let active = engine_present(&old.board, i) || engine_present(&new.board, i);
    let growth = ((delta + scaling * 2) as f32 / 40.).ln_1p().min(3.);
    let reserve = (new.gold - old.gold + new.free_refreshes - old.free_refreshes) as f32;
    let combo = if active && growth > 0. {
        events.clamp(0, 3) as f32
    } else {
        0.
    };
    cfg.scaling * growth
        + cfg.fuel * (earned + cards.max(0)).min(4) as f32 * 0.35
        + cfg.trigger * combo * 0.35
        + cfg.reserve * reserve.clamp(-5., 5.) * 0.15
        + cfg.recycle * sold.min(2) as f32 * growth.min(1.) * 0.4
        + cfg.tempo * (new.board.len() as f32 - old.board.len() as f32)
}

// Compare legal activation targets on independent copies. In particular,
// discarding a middle card can also destroy both neighbouring engine pieces.
fn activation_target(g: &Game, p: usize, style: u8) -> Option<Action> {
    let cfg = effects(style)?;
    let old = &g.players[p];
    let Pending::Target {
        options,
        cont: taverngym::state::Continuation::Activate { .. },
    } = old.pending.last()?
    else {
        return None;
    };
    let i = (style as usize - 10) % 10;
    let mask = g.legal_mask(p);
    let keep = |pl: &Player| pl.hand.iter().filter(|h| is_core(h.item.card(), i)).count() as f32;
    (0..options.len().min(16))
        .filter_map(|k| {
            let a = Action::Choose(k);
            if !mask[a.encode()] {
                return None;
            }
            let mut copy = g.clone();
            copy.rng = Rng::new(0xe331 + u64::from(g.turn));
            copy.apply(p, a).ok()?;
            let new = &copy.players[p];
            if !new.alive || copy.turn != g.turn {
                return None;
            }
            let value = effect_value(old, new, i, cfg)
                + (keep(new) - keep(old)) * 2.
                + (new.gold - old.gold) as f32 * 0.25
                + (new.hand.len() as f32 - old.hand.len() as f32) * 0.1
                + (new.health + new.armor - old.health - old.armor) as f32 * 0.4;
            Some((a, value))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|v| v.0)
}

// Give spells, magnetic plays and activations their own search slots, even on a full board.
fn effect_routes(g: &Game, p: usize, base: Action, result: &mut Vec<Route>) {
    let pl = &g.players[p];
    let mask = g.legal_mask(p);
    let legal = |a: Action| mask.get(a.encode()).copied().unwrap_or(false);
    for k in 0..pl.board.len() {
        let a = Action::Activate(k);
        if a != base && legal(a) {
            result.push(single(a));
        }
    }
    for (h, entry) in pl.hand.iter().take(taverngym::actions::N_HAND).enumerate() {
        if matches!(entry.item, Item::Spell { .. }) {
            let a = Action::Play { hand: h, pos: 0 };
            if a != base && legal(a) {
                result.push(single(a));
            }
        } else if db().get(entry.item.card()).kw.has(Kw::MAGNETIC) {
            if let Some((board, _)) = pl
                .board
                .iter()
                .enumerate()
                .filter(|(k, _)| legal(Action::Magnetize { hand: h, board: *k }))
                .max_by_key(|(_, m)| (m.has(Kw::DIVINE_SHIELD), m.atk))
            {
                let a = Action::Magnetize { hand: h, board };
                if a != base {
                    result.push(single(a));
                }
            }
        }
    }
    for (k, b) in pl.shop.iter().enumerate() {
        if !matches!(b.item, Item::Spell { .. }) || !legal(Action::Buy(k)) {
            continue;
        }
        let card = b.item.card();
        result.push(Route {
            steps: VecDeque::from([Intent::Buy(b.sid, card), Intent::Play(card, None)]),
            old_hand: pl.hand.iter().map(|h| h.hid).collect(),
            ..Default::default()
        });
    }
    // Reinvest proceeds of a trade in a second, still-visible purchase.
    if let Some(mut chain) = result.iter().find(|r| r.cycle).cloned() {
        if let Some((_, next)) = pl
            .shop
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                !chain
                    .steps
                    .iter()
                    .any(|step| matches!(step,Intent::Buy(s,_) if *s==b.sid))
            })
            .filter_map(|(k, b)| g.slot_price(p, k).map(|(cost, _, _)| (cost, b)))
            .filter(|(cost, b)| *cost <= 2 && matches!(b.item, Item::Spell { .. }))
            .min_by_key(|(price, _)| *price)
        {
            chain.old_hand = pl.hand.iter().map(|h| h.hid).collect();
            chain
                .steps
                .push_back(Intent::Buy(next.sid, next.item.card()));
            chain.steps.push_back(Intent::Play(next.item.card(), None));
            result.push(chain);
        }
    }
}
