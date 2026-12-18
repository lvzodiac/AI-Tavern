// Built only into the offline league executable. Seat numbers are independent
// of the learner's opening. No policy here receives a mutable model or gradient.
static SPECIALISTS: std::sync::OnceLock<Model> = std::sync::OnceLock::new();
static AUDIT_LINEUPS: std::sync::OnceLock<()> = std::sync::OnceLock::new();
// Each seat evolves its own coefficients. An absent profile retains the original
// guide bot, including its exact historical decisions.
#[derive(Clone, serde::Deserialize)]
struct SpecialistProfile {
    core: f32,
    link: f32,
    retain: f32,
    pivot: f32,
    level: f32,
    economy: f32,
    search: f32,
    #[serde(default)]
    effects: Option<EffectProfile>,
}
static SPECIALIST_PROFILES: std::sync::OnceLock<Vec<Option<SpecialistProfile>>> =
    std::sync::OnceLock::new();

fn profile(seat: usize) -> Option<&'static SpecialistProfile> {
    SPECIALIST_PROFILES.get()?.get(seat)?.as_ref()
}

fn audit_lineups(g: &Game, p: usize, seed: u64, last_recruit: &[u32; 8],
                 activity: &[EffectActivity; 8]) -> Vec<serde_json::Value> {
    (0..8).map(|rel| {
        let j = (p + rel) % 8;
        let pl = &g.players[j];
        let specialist = if rel == 0 || SPECIALISTS.get().is_none() { None } else { Some(seat(seed, rel)) };
        let board: Vec<_> = pl.last_board.iter().map(|m| {
            let d = db().get(m.card);
            json!({
                "id": engine_id(m.card), "name": d.name_zh, "atk": m.atk, "hp": m.hp,
                "tier": m.tier, "golden": m.golden, "keywords": m.kw.0, "races": m.races.0,
                "shield": m.has(Kw::DIVINE_SHIELD), "venom": m.has(Kw::VENOMOUS),
                "reborn": m.has(Kw::REBORN), "windfury": m.has(Kw::WINDFURY),
                "attached": m.attached.iter().map(|&c| engine_id(c)).collect::<Vec<_>>(),
                "text": d.text_zh
            })
        }).collect();
        json!({
            "seat": specialist, "place": pl.placement, "turn": last_recruit[j], "tier": pl.tier,
            "lobby_races": g.lobby_races.0,
            "effects": effect_audit(pl, activity[j]),
            "direction": specialist.map(|s| direction(g, j, s)), "board": board
        })
    }).collect()
}

include!("specialist_effects.rs");

fn seat(seed: u64, rel: usize) -> usize {
    (rel - 1 + (seed / 8 % 7) as usize) % 7
}

// Tribe bit indices from TavernGym. Each seat has a primary plan, alternative
// plans and a distinct preference for pivoting, tempo and spell economy.
const PRIORITIES: [[usize; 10]; 7] = [
    [4, 7, 3, 2, 6, 9, 8, 1, 0, 5], // shields and magnetic
    [9, 8, 0, 5, 1, 4, 7, 2, 3, 6], // discard / deity
    [2, 7, 5, 3, 1, 4, 6, 0, 8, 9], // end of turn
    [8, 0, 9, 4, 5, 7, 2, 3, 1, 6], // deathrattles / overflow
    [6, 5, 3, 1, 2, 9, 4, 7, 0, 8], // buy, sell, cast
    [1, 2, 6, 9, 3, 7, 8, 0, 4, 5], // self damage and tavern scaling
    [3, 5, 4, 6, 7, 0, 9, 8, 2, 1], // keywords and generated spells
];
const CORES: [&[&str]; 10] = [
    &[
        "BGS_018",
        "BG35_602",
        "BG26_802",
        "BG34_Giant_595",
        "BG34_Giant_609",
        "BG37_328",
        "BG25_354",
    ],
    &[
        "BG31_871",
        "BG26_523",
        "BG32_892",
        "BG34_PreMadeChamp_011",
        "BG34_500",
        "BG36_762",
    ],
    &[
        "BG24_003",
        "BG32_822",
        "BG37_011",
        "BG26_ICC_901",
        "BG34_Giant_064",
        "BG37_Giant_306",
    ],
    &[
        "BG36_352",
        "BG37_883",
        "BG37_888",
        "BG34_Giant_032",
        "BG37_014",
        "BG34_500",
    ],
    &[
        "BGS_071",
        "BG37_019",
        "BG37_173",
        "BG34_175",
        "BG34_Giant_120",
        "BG37_182",
    ],
    &["BG33_893", "BG22_403", "BG26_354", "BG37_022", "BG_LOE_077"],
    &[
        "BG33_823",
        "BG37_033",
        "BG25_032",
        "BG26_810",
        "BG33_826",
        "BG34_Giant_327",
    ],
    &["BG35_431", "BG33_884", "BG28_583", "BG33_885", "BG33_883"],
    &[
        "BG30_124",
        "BG30_129",
        "BG25_354",
        "BG34_Giant_590",
        "BG34_694",
        "BG34_Giant_082",
    ],
    &[
        "BG36_109", "BG36_113", "BG37_512", "BG37_514", "BG37_521", "BG37_510", "BG36_097",
        "BG37_052",
    ],
];
const SUPPORT: [&[&str]; 10] = [
    &["BGS_078", "BG19_010", "BG26_800", "BG37_322"],
    &["BG26_174", "BG32_873", "BG32_821", "BG26_ICC_901"],
    &["BG37_012", "BG28_590", "BG31_301", "BG21_015", "BG27_005"],
    &[
        "BG28_707",
        "BG34_Giant_676",
        "BG_LOE_077",
        "BG37_016",
        "BG35_881",
    ],
    &["BG37_018", "BG37_180", "BG33_809", "BG_TTN_401", "BG29_611"],
    &["BG27_556", "BG35_143", "BG37_862", "BG37_Giant_805"],
    &["BG27_005", "BG36_521", "BG33_825", "BG33_821", "BG36_520"],
    &["BG26_ICC_901", "BG37_034", "BG20_104", "BG37_035"],
    &["BG28_309", "BG28_300", "BGS_078", "BG34_692", "BG37_871"],
    &[
        "BG36_106", "BG37_022", "BG33_823", "BG36_099", "BG37_051", "BG25_354",
    ],
];
fn tribe(i: usize) -> Races {
    Races(1u16 << i)
}
fn fits(m: &Minion, i: usize) -> bool {
    m.races != Races::ALL && m.races.intersects(tribe(i))
}
fn is_core(c: CardId, i: usize) -> bool {
    CORES[i].contains(&engine_id(c))
}
fn direction(g: &Game, j: usize, seat: usize) -> usize {
    let p = &g.players[j];
    let mut best = (i32::MIN, 0);
    for (rank, &i) in PRIORITIES[seat].iter().enumerate() {
        if !g.lobby_races.intersects(tribe(i)) {
            continue;
        }
        let cards = p
            .board
            .iter()
            .map(|m| m.card)
            .chain(p.hand.iter().map(|h| h.item.card()));
        let core = cards.filter(|&c| is_core(c, i)).count() as i32;
        let bodies = p.board.iter().filter(|m| fits(m, i)).count() as i32;
        let visible = p.shop.iter().filter(|b| is_core(b.item.card(), i)).count() as i32;
        let pref = [16, 18, 15, 19, 11, 14, 12][seat] - rank as i32 * 2;
        let score = if let Some(cfg) = profile(seat) {
            let preference = pref + if rank == 0 { 6 } else { 0 };
            (preference as f32 * cfg.pivot + core as f32 * 10. + bodies as f32 * 2.
                + visible as f32 * 5.) as i32
        } else {
            pref + if rank == 0 { 6 } else { 0 } + core * 8 + bodies * 2 + visible * 3
        };
        if score > best.0 {
            best = (score, i)
        }
    }
    best.1
}
// Called only with a private rival style. Evaluate the same engine on the
// bench and in the shop so a synergy piece is not immediately sold again.
fn specialty(g: &Game, j: usize, card: CardId, style: u8, own: bool) -> f32 {
    let seat = (style as usize - 10) / 10;
    let i = (style as usize - 10) % 10;
    let board = &g.players[j].board;
    let d = db().get(card);
    let id = engine_id(card);
    let peers = board.iter().filter(|m| fits(m, i)).count().min(5) as f32;
    let cores = board.iter().filter(|m| is_core(m.card, i)).count().min(3) as f32;
    let mut score = if is_core(card, i) {
        2.6 + 0.46 * peers
    } else if SUPPORT[i].contains(&id) {
        1.55 + 0.26 * cores
    } else if d.races.intersects(tribe(i)) {
        0.68 + 0.46 * cores
    } else {
        0.
    };
    let has = |id: &str| board.iter().any(|m| engine_id(m.card) == id);
    // Conditional links from the S15 37.2.2 visual guides. Some enablers
    // belong to another tribe, so allow the link without forcing a pivot.
    let synergy = match (i, id) {
        (0, "BGS_078") if has("BGS_018") => 3.5,
        (0, "BG19_010" | "BG26_800") if has("BG35_602") || has("BGS_018") => 2.,
        (1, "BG31_871") if has("BG32_892") && has("BG32_873") => 3.,
        (1, "BG32_873" | "BG26_174") if has("BG26_523") || has("BG32_892") => 2.4,
        (2, "BG31_301") if has("BG24_003") || has("BG37_012") => 2.,
        (2, "BG33_823" | "BG33_825" | "BG27_005") if has("BG32_822") => 2.5,
        (3, "BG28_707" | "BG34_Giant_676") if has("BG36_352") => 3.,
        (3, "BG37_016" | "BG35_881") if has("BG37_888") || has("BG37_883") => 2.,
        (4, "BG37_018") if has("BG_TTN_401") => 3.,
        (4, "BG_TTN_401") if has("BG37_018") || has("BG_TTN_401") => 2.8,
        (4, _) if d.kw.has(Kw::MAGNETIC) && (has("BG37_019") || has("BG34_175")) => 3.1,
        (5, "BG37_022") if has("BG33_893") => 2.,
        (6, "BG33_825") if has("BG33_823") || has("BG33_821") => 3.,
        (6, "BG33_821" | "BG33_820") if has("BG33_825") || has("BG33_826") => 2.2,
        (7, "BG28_583") if has("BG35_431") || has("BG37_034") => 2.,
        (8, "BGS_078" | "BG37_871" | "BG25_354") if has("BG34_694") => 3.,
        (8, "BG34_694") if has("BG30_129") || has("BG30_124") => 3.,
        (8, "BG30_129" | "BG30_124") if has("BG34_694") => 3.,
        (9, "BG37_022" | "BG33_823" | "BG33_825") if has("BG36_109") => 3.,
        (9, "BG37_052") if has("BG37_514") || has("BG37_521") => 3.,
        (9, "BG37_051" | "BG36_113") if g.deity.is_some() => 1.8,
        _ => 0.,
    };
    if id == "BG25_354" {
        let count = board
            .iter()
            .filter(|m| db().get(m.card).mech.has(Mech::DEATHRATTLE))
            .count();
        score = if count == 0 {
            0.
        } else {
            1.6 * count.min(4) as f32
        };
    }
    if id == "BG26_ICC_901" {
        score = 1.65
            * board
                .iter()
                .filter(|m| db().get(m.card).mech.has(Mech::END_OF_TURN))
                .count()
                .min(4) as f32;
    }
    if id == "BG_LOE_077" && i != 5 {
        score = 0.
    }
    if i == 9
        && id == "BG36_097"
        && !board
            .iter()
            .any(|m| matches!(engine_id(m.card), "BG36_099" | "BG37_052" | "BG37_512"))
    {
        score = 0.
    }
    if i == 4 && d.kw.has(Kw::DIVINE_SHIELD) && d.races.intersects(Races::MECH) {
        score += 0.85;
    }
    if i == 8 && d.mech.has(Mech::DEATHRATTLE) && d.races.intersects(Races::UNDEAD) {
        score += 1.25;
    }
    if i == 1
        && id == "BG26_174"
        && board
            .iter()
            .any(|m| matches!(engine_id(m.card), "BG32_892" | "BG26_523"))
    {
        score += 2.8;
    }
    if i == 9 && d.races.intersects(Races::ABERRATION) && g.deity.is_some() {
        score += 0.85;
    }
    if i == 2 && d.mech.has(Mech::END_OF_TURN) && d.races.intersects(Races::DRAGON) {
        score += 0.65;
    }
    if let Some(cfg) = profile(seat) {
        // Protect a working engine from a superficially bigger replacement.
        // The same synergy is valued on the shop and on the current board.
        let link = specialty_links(g, j, i, card);
        let extra = if own && is_core(card, i) { cfg.retain * (0.5 + link) } else { 0. };
        let danger = if g.turn >= 8 && g.players[j].health + g.players[j].armor <= 12 { 0.65 } else { 1. };
        let early = if g.turn <= 3 { 0.25 } else { 1. };
        return (cfg.core * score + cfg.link * (synergy + link) + extra) * danger * early
            + 0.42 * growth_bonus(g, j, card, 2, own);
    }
    score += synergy;
    if !own && g.turn >= 8 && g.players[j].health + g.players[j].armor <= 12 {
        score *= 0.68;
    }
    if g.turn <= 3 {
        score *= 0.32;
    }
    score * [1., 1.08, 0.92, 1.10, 0.9, 1., 0.95][seat] + 0.42 * growth_bonus(g, j, card, 2, own)
}

fn specialty_links(g: &Game, j: usize, i: usize, card: CardId) -> f32 {
    let board = &g.players[j].board;
    let id = engine_id(card);
    let have = |ids: &[&str]| board.iter().any(|m| ids.contains(&engine_id(m.card)));
    let pair = |a: &[&str], b: &[&str]| {
        f32::from((a.contains(&id) && have(b)) || (b.contains(&id) && have(a)))
    };
    match i {
        4 => 2. * pair(&["BG37_019", "BG34_175", "BG34_Giant_120"],
                      &["BG37_182", "BG37_180", "BGS_071", "BG37_018", "BG_TTN_401"])
            + f32::from(db().get(card).kw.has(Kw::MAGNETIC) && have(&["BG37_019", "BG34_175", "BG34_Giant_120"])),
        9 => 2.5 * pair(&["BG36_109", "BG36_097", "BG36_106"],
                       &["BG37_052", "BG37_512", "BG36_099", "BG37_514", "BG37_521"]),
        2 => 2. * pair(&["BG24_003", "BG37_012", "BG32_822"],
                      &["BG26_ICC_901", "BG31_301", "BG27_005", "BG37_Giant_306"]),
        8 => 2.5 * pair(&["BG30_129", "BG30_124"],
                       &["BG34_694", "BG25_354", "BG28_300", "BG37_871", "BG28_309", "BGS_078"]),
        6 => 2. * pair(&["BG37_033", "BG33_826", "BG25_032", "BG26_810", "BG34_Giant_327"],
                      &["BG33_823", "BG33_825", "BG33_821", "BG33_820", "BG27_005"]),
        1 => 2.5 * pair(&["BG32_892", "BG26_523"], &["BG26_174", "BG32_873"]),
        3 => 2. * pair(&["BG37_883", "BG37_888"],
                      &["BG37_034", "BG37_035", "BG37_016", "BG35_881", "BG37_014"]),
        _ => 0.,
    }
}

fn specialist_level(g: &Game, p: usize, style: u8) -> f32 {
    let s = &g.players[p];
    let seat = (style as usize - 10) / 10;
    let Some(cfg) = profile(seat) else { return 0.; };
    if s.tier >= 5 || s.health + s.armor <= 12 || s.board.len() < 3 { return 0.; }
    if g.turn >= 4 { cfg.level } else { 0. }
}

fn specialist_cycle_card(g: &Game, p: usize, style: u8, card: CardId, sid: Option<u32>) -> bool {
    let i = (style as usize - 10) % 10;
    let player = &g.players[p];
    let has = |ids: &[&str]| player.board.iter().any(|m| ids.contains(&engine_id(m.card)));
    let def = db().get(card);
    let price = sid.and_then(|id| player.shop.iter().position(|x|x.sid==id))
        .and_then(|slot|g.slot_price(p,slot)).map(|x|x.0).unwrap_or(0);
    match i {
        4 => def.races.intersects(Races::MECH) && has(&["BG34_Giant_120","BG34_175","BG37_019"]),
        9 => has(&["BG36_109"]) && price <= 2,
        2 => def.races.intersects(Races::DRAGON) && has(&["BG37_011","BG32_822"]),
        3 => def.races.intersects(Races::ELEMENTAL) && has(&["BG34_Giant_032","BG36_352","BG37_014"]),
        6 => price <= 2 && has(&["BG37_033","BG33_826","BG33_823","BG26_810"]),
        5 => def.tier <= 3 && has(&["BG33_893"]),
        _ => false,
    }
}

fn specialist_route_value(before: &Game, after: &Game, p: usize, style: u8, x: &[f32; PLAN]) -> f32 {
    let seat = (style as usize - 10) / 10;
    let i = (style as usize - 10) % 10;
    let cfg = profile(seat).unwrap();
    let engines = |g: &Game| -> f32 {
        g.players[p].board.iter().map(|m| {
            f32::from(is_core(m.card, i)) + specialty_links(g,p,i,m.card) / 3.
        }).sum()
    };
    let reserve = (engines(after) - engines(before)).clamp(-3., 3.);
    let economy = if let Some(weights) = &cfg.effects {
        effect_value(&before.players[p], &after.players[p], i, weights)
    } else {
        cfg.economy * (x[9] + x[10] + x[11] + x[17] * 0.6)
    };
    cfg.search * (0.7 * x[4] + 0.4 * x[13] + cfg.link * reserve + 0.5 * x[8]
        + cfg.level * x[6] * 0.4 + economy
        + 0.7 * x[15] + 0.25 * x[3])
}

fn specialist_turn(g: &mut Game, j: usize, rel: usize, seed: u64, net: &Model, activity: &mut EffectActivity) {
    let seat = seat(seed, rel);
    let i = direction(g, j, seat);
    let mut mem = Memory {
        opponent: true,
        growth: (10 + 10 * seat + i) as u8,
        ..Default::default()
    };
    let mut rng = Rng::new(100 + seat as u64);
    let turn = g.turn;
    let mut positioned = false;
    let mut ordered = false;
    let mut route = Route::default();
    let mut searches = 0;
    let extended = effects(mem.growth).is_some();
    let primary = PRIORITIES[seat][0];
    let initial = g.players[j].board.clone();
    let mut refilled = false;
    let mut reused = false;
    let mut active = false;
    for _ in 0..200 {
        if g.turn != turn || !g.needs_action(j) {
            break;
        }
        if g.auto_claim_buddy(j) {
            continue;
        }
        let forced = if !route.steps.is_empty() && g.players[j].pending.is_empty() {
            let next = route.next(g,j);
            if next.is_none() { route = Route::default(); }
            next
        } else { None };
        let locked = mem.buy.is_some() || forced.is_some();
        let mut a = forced.unwrap_or_else(|| choose(g, j, net, 3, &mut rng, &mut [], &mut mem));
        let p = &g.players[j];
        if !locked && p.pending.is_empty() && p.actions_this_turn < 42 && turn >= 4 {
            let mask = g.legal_mask(j);
            let ok = |a: Action| mask.get(a.encode()).copied().unwrap_or(false);
            let has = |id: &str| p.board.iter().any(|m| engine_id(m.card) == id);
            let spell_engine = has("BG31_871")
                || has("BG28_707")
                || has("BG37_328")
                || has("BG27_005")
                || has("BG33_826")
                || has("BG32_822")
                || has("BG37_033")
                || has("BG34_PreMadeChamp_011")
                || (has("BG32_892") && (has("BG26_174") || p.health + p.armor > 12));
            if matches!(
                a,
                Action::Refresh | Action::EndTurn | Action::Sell(_) | Action::Buy(_)
            ) {
                let core_buy = mem.buy.is_some_and(|c| is_core(c, i))
                    || matches!(a,Action::Buy(k) if is_core(p.shop[k].item.card(),i));
                if !core_buy
                    && spell_engine
                    && p.hand.len() < 9
                    && let Some(k) = p
                        .shop
                        .iter()
                        .enumerate()
                        .filter(|(k, b)| {
                            matches!(b.item, Item::Spell { .. }) && ok(Action::Buy(*k))
                        })
                        .filter_map(|(k, _)| g.slot_price(j, k).map(|(price, _, _)| (k, price)))
                        .filter(|(_, price)| *price <= if let Some(cfg) = profile(seat) {
                            cfg.economy.round().clamp(1.,3.) as i32
                        } else if seat == 4 { 2 } else { 1 })
                        .min_by_key(|v| v.1)
                        .map(|v| v.0)
                {
                    mem.buy = None;
                    a = Action::Buy(k);
                }
            }
            if matches!(a, Action::Refresh | Action::EndTurn) && p.hand.len() < 9 {
                if let Some(k) = p
                    .board
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| ok(Action::Activate(*k)))
                    .max_by_key(|(_, m)| is_core(m.card, i))
                    .map(|(k, _)| k)
                {
                    a = Action::Activate(k);
                }
            }
            if a == Action::EndTurn && !ordered && p.board.len() >= 3 {
                ordered = true;
                let desired = match i {
                    8 => "BG34_694",
                    0 => "BGS_018",
                    9 => "BG37_051",
                    _ => "",
                };
                if !desired.is_empty()
                    && let Some(from) = p.board.iter().position(|m| engine_id(m.card) == desired)
                {
                    let to = usize::from(engine_id(p.board[0].card) == "BGS_078");
                    if from != to && ok(Action::Move { from, to }) {
                        a = Action::Move { from, to };
                    }
                }
            }
            if a == Action::EndTurn && !positioned && p.board.len() >= 3 {
                positioned = true;
                let lead = p.board.iter().enumerate().max_by_key(|(_, m)| {
                    let id = engine_id(m.card);
                    if id == "BGS_078" {
                        6
                    } else if (i == 8 && id == "BG34_694")
                        || (i == 0 && id == "BGS_018")
                        || (i == 9 && id == "BG37_051")
                    {
                        5
                    } else if id == "BG25_354" || id == "BG30_129" {
                        -1
                    } else if i == 8 && db().get(m.card).mech.has(Mech::DEATHRATTLE) {
                        4
                    } else if m.has(Kw::WINDFURY) {
                        4
                    } else if m.has(Kw::DIVINE_SHIELD) {
                        3
                    } else {
                        0
                    }
                });
                if let Some((k, m)) = lead
                    && k != 0
                    && (m.has(Kw::WINDFURY)
                        || m.has(Kw::DIVINE_SHIELD)
                        || engine_id(m.card) == "BGS_078"
                        || i == 8)
                    && ok(Action::Move { from: k, to: 0 })
                {
                    a = Action::Move { from: k, to: 0 }
                }
            }
        }
        if let Some(cfg) = profile(seat)
            && !locked && !mem.buy.is_some()
            && route.steps.is_empty() && searches < if extended && turn>=8 {3} else {2} && cfg.search > 0.
            && g.turn >= 5 && g.players[j].board.len() >= 4
            && g.players[j].pending.is_empty() && g.players[j].hand_page == 0
            && g.players[j].actions_this_turn < 36
            && (matches!(a, Action::Buy(_) | Action::Sell(_) | Action::Refresh |
                Action::Upgrade | Action::Activate(_) | Action::EndTurn)
                || extended && matches!(a,Action::Play{..}|Action::Magnetize{..}))
            && let Some((mut selected, alternative)) =
                branch_choice(g, j, net, a, &mem, false, &mut rng, &mut [])
        {
            searches += 1;
            if alternative && let Some(first) = selected.next(g,j) {
                mem.buy = None;
                a = first;
                route = selected;
            }
        }
        let pl = &g.players[j];
        active |= engine_present(&pl.board,primary);
        let cash = pl.gold;
        let hand = pl.hand.len();
        let spent = pl.stats.gold_spent_total;
        assert!(
            g.apply(j, a).is_ok(),
            "illegal specialist move {seed} seat {seat} {a:?}"
        );
        let pl = &g.players[j];
        if a != Action::EndTurn && g.turn == turn {
            reused |= refilled && (pl.stats.gold_spent_total > spent ||
                matches!(a,Action::Play{..}|Action::Magnetize{..}));
            refilled |= pl.gold > cash || (pl.hand.len() > hand && !matches!(a,Action::Buy(_)));
        }
        if pl.ended_turn || !pl.alive {
            break;
        }
    }
    let last = &g.players[j].last_board;
    let growth = retained_growth(&initial,last);
    if active && growth > 0 {
        activity.powered_turns += 1;
        activity.gains += growth;
        activity.reused_turns += u32::from(reused);
    }
    if turn == 12 { activity.turn12 = last.iter().map(permanent).sum(); }
    if turn == 14 { activity.turn14 = last.iter().map(permanent).sum(); }
}

fn rival_rows(g: &Game, p: usize, seed: u64) -> Vec<[usize; 6]> {
    (1..8)
        .map(|rel| {
            let j = (p + rel) % 8;
            let pl = &g.players[j];
            let seat = seat(seed, rel);
            let i = direction(g, j, seat);
            let board = &pl.last_board;
            [
                seat,
                i,
                pl.placement as usize,
                board.iter().filter(|m| fits(m, i)).count(),
                board.iter().filter(|m| is_core(m.card, i)).count(),
                board.len(),
            ]
        })
        .collect()
}
