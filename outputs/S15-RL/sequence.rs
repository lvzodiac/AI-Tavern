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
use serde::{Deserialize, Serialize};
use std::fs;
use taverngym::{cards::db, rng::Rng, types::{Mech, Races}};
const F: usize = 22;
const H: usize = 12;
const BASE: usize = F * H + H;
fn upgrade_index() -> usize {
    BASE + db().len()
}
const BATCH: usize = 256;
const TW_LEN: usize = 7;
fn regular_len() -> usize {
    upgrade_index() + 1
}
fn tw_offset() -> usize {
    regular_len()
}
const LINKS:usize=24;
const PLAN:usize=32;
fn plan_start()->usize { link_start()+LINKS }
fn weights_len()->usize { plan_start()+PLAN }
fn link_start() -> usize {
    regular_len() + TW_LEN + db().len() + 1
}
static TW: std::sync::OnceLock<()> = std::sync::OnceLock::new();
const PATCH: &str = "37.2.2.260263";
const POLICY: &str = "37.2.2.260263-r2";
const WORKERS: usize = 1;
#[derive(Serialize, Deserialize, Clone)]
struct Model {
    version: String,
    batch: usize,
    theta: Vec<f32>,
    m: Vec<f32>,
    v: Vec<f32>,
    avg: f32,
}
fn random(r: &mut Rng) -> f32 {
    ((r.next_u64() >> 40) as f32) / 16777216.
}
impl Model {
    fn init() -> Self {
        let n = weights_len();
        let mut r = Rng::new(1978);
        let mut theta = vec![0.; n];
        for x in &mut theta[..BASE] {
            *x = (random(&mut r) - 0.5) * 0.28;
        }
        Self {
            version: POLICY.into(),
            batch: 0,
            theta,
            m: vec![0.; n],
            v: vec![0.; n],
            avg: 4.5,
        }
    }
    fn load(path: &str) -> Self {
        let m: Self = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert!(m.version == PATCH || m.version == POLICY);
        let mut m = m;
        if m.theta.len() == BASE + db().len() {
            m.theta.push(0.);
            m.m.push(0.);
            m.v.push(0.);
        }
        assert!(m.theta.len() == regular_len() || m.theta.len() == link_start() || m.theta.len() == plan_start() || m.theta.len() == weights_len());
        assert_eq!(m.m.len(), m.theta.len());
        assert_eq!(m.v.len(), m.theta.len());
        m.theta.resize(weights_len(), 0.);
        m.m.resize(weights_len(), 0.);
        m.v.resize(weights_len(), 0.);
        m.version = POLICY.into();
        m
    }
    fn save(&self) {
        let name = format!(
            "models/{}b{:04}.json",
            if GROWTH_TRAIN.get().is_some() {
                "growth-"
            } else if TW.get().is_some() && TRAINED_RIVALS.get().is_some() {
                "timewarp-peer-"
            } else if TW.get().is_some() {
                "timewarp-"
            } else if RISK.get().is_some() {
                "league-risk-"
            } else {
                "league-mean-"
            },
            self.batch
        );
        let tmp = format!("{name}.tmp");
        assert!(
            !std::path::Path::new(&name).exists(),
            "checkpoint exists: {name}"
        );
        fs::write(&tmp, serde_json::to_vec(self).unwrap()).unwrap();
        fs::rename(tmp, name).unwrap();
    }
    fn update(&mut self, g: &[f32], place: f32) {
        self.batch += 1;
        self.avg = 0.8 * self.avg + 0.2 * place;
        let t = self.batch as i32;
        for (i, &d) in g.iter().enumerate() {
            if i < plan_start() { continue; }
            let x = d / BATCH as f32;
            self.m[i] = 0.9 * self.m[i] + 0.1 * x;
            self.v[i] = 0.99 * self.v[i] + 0.01 * x * x;
            let step = 0.018;
            let corr = self.m[i]
                / (1. - 0.9f32.powi(t))
                / ((self.v[i] / (1. - 0.99f32.powi(t))).sqrt() + 0.0001);
            self.theta[i] = (self.theta[i] * 0.9996 + step * corr).clamp(-3.5, 3.5);
            assert!(self.theta[i].is_finite());
        }
    }
}
struct OptionScore {
    links: [f32; LINKS],
    idx: usize,
    card: usize,
    x: [f32; F],
    h: [f32; H],
    z: f32,
    prob: f32,
    upgrade: bool,
}
fn features(g: &Game, p: usize, m: &Minion, on_board: bool) -> [f32; F] {
    let s = &g.players[p];
    let d = db().get(m.card);
    let count = s
        .board
        .iter()
        .filter(|b| b.eid != m.eid && !b.golden && b.card == m.card)
        .count()
        + s.hand.iter().filter(|b| b.item.card() == m.card).count();
    let friends = s
        .board
        .iter()
        .filter(|b| b.eid != m.eid && b.races.intersects(m.races))
        .count();
    let b = |v: bool| if v { 1. } else { 0. };
    let key = |v| b(m.has(v));
    let effect = |v| b(d.mech.has(v));
    [
        1.,
        (g.turn as f32 - 6.) / 5.,
        s.board.len() as f32 / 7.,
        (s.health + s.armor) as f32 / 35.,
        m.tier as f32 / 5.,
        (m.atk.max(0) as f32).ln_1p() / 3.,
        (m.hp.max(0) as f32).ln_1p() / 3.,
        friends as f32 / 4.,
        b(count >= 1),
        b(count >= 2),
        key(Kw::DIVINE_SHIELD),
        key(Kw::REBORN),
        key(Kw::RESILIENT),
        key(Kw::WINDFURY),
        key(Kw::VENOMOUS),
        effect(Mech::BATTLECRY),
        effect(Mech::DEATHRATTLE),
        effect(Mech::END_OF_TURN),
        effect(Mech::RALLY),
        b(m.golden),
        b(on_board),
        b(d.spellcraft.is_some()),
    ]
}
fn encode(net: &Model, g: &Game, p: usize, m: &Minion, i: usize, board: bool) -> OptionScore {
    let x = features(g, p, m, board);
    let mut h = [0.; H];
    let card = BASE + m.card.idx();
    let mut z = net.theta[card];
    for j in 0..H {
        let mut u = 0.;
        for k in 0..F {
            u += net.theta[j * F + k] * x[k];
        }
        h[j] = u.tanh();
        z += h[j] * net.theta[H * F + j];
    }
    // Fixed prior on immediate stats. The bounded residual learns longer term value.
    let val = score(m, 3) as f32;
    z += (val / 12.).ln_1p() * 3.6
        + 0.38 * x[7]
        + 0.25 * x[8]
        + (if board { 0. } else { 3.2 * x[9] })
        + 0.7 * x[17]
        + 0.4 * x[16];
    let mut links=[0.;LINKS];
    if g.turn >= 5 && (net.theta[link_start()..].iter().any(|v| *v!=0.) || GROWTH_TRAIN.get().is_some() && net.batch>=1) {
        let s=&g.players[p];
        let (tribe,weight)=engine_profile(engine_id(m.card));
        let mut engines=0.;
        let mut friends=0.;
        let mut dr=0.;
        let mut end=0.;
        let mut shield=0.;
        let mut brann=0.;
        let mut drakkari=0.;
        let mut magnet=0.;
        for a in &s.board {
            if a.eid==m.eid { continue; }
            let id=engine_id(a.card);
            let (r,w)=engine_profile(id);
            if w>0. && m.races.intersects(r) { engines+=0.5; }
            if tribe.intersects(a.races) { friends+=0.2; }
            let def=db().get(a.card);
            dr+=f32::from(def.mech.has(Mech::DEATHRATTLE))*0.25;
            end+=f32::from(def.mech.has(Mech::END_OF_TURN))*0.25;
            shield+=f32::from(a.has(Kw::DIVINE_SHIELD))*0.25;
            brann+=f32::from(id=="BG_LOE_077");
            drakkari+=f32::from(id=="BG26_ICC_901");
            magnet+=f32::from(matches!(id,"BG34_175"|"BG37_019"|"BG34_Giant_120"));
        }
        let core=weight/2.5;
        let late=((g.turn as f32-6.)/6.).clamp(0.,1.);
        let fragile=f32::from(s.health+s.armor<=14);
        let me=f32::from(m.has(Kw::MAGNETIC));
        let key=engine_id(m.card);
        links=[core,core*friends,engines,core*late,engines*late,core*fragile,engines*fragile,
            x[15]*brann,x[17]*drakkari,f32::from(key=="BG26_ICC_901")*end,
            f32::from(key=="BG_LOE_077")*x[7],me*magnet,shield*f32::from(key=="BG37_019"),
            dr*f32::from(matches!(key,"BG34_Giant_609"|"BG37_876"|"BG30_129")),
            x[7]*late,x[9]*late,x[8]*engines,x[10]*engines,x[14]*late,
            x[17]*late,x[16]*late,x[5]*fragile,x[6]*fragile,late];
        z+=links.iter().zip(&net.theta[link_start()..]).map(|(v,w)|v*w).sum::<f32>();
    }
    OptionScore {
        links,
        idx: i,
        card,
        x,
        h,
        z,
        prob: 0.,
        upgrade: false,
    }
}
fn upgrade_option(net: &Model, g: &Game, p: usize, preferred: bool) -> OptionScore {
    let s = &g.players[p];
    let mut x = [0.; F];
    x[0] = 1.;
    x[1] = (g.turn as f32 - 6.) / 5.;
    x[2] = s.board.len() as f32 / 7.;
    x[3] = (s.health + s.armor) as f32 / 35.;
    x[4] = s.tier as f32 / 5.;
    x[5] = s.gold as f32 / 10.;
    x[6] = g.upgrade_price(p) as f32 / 10.;
    x[7] = (s.board.iter().map(|m| (m.atk + m.hp).max(0)).sum::<i32>() as f32).ln_1p() / 5.;
    let mut h = [0.; H];
    let mut z = net.theta[upgrade_index()];
    for j in 0..H {
        let mut v = 0.;
        for k in 0..F {
            v += net.theta[j * F + k] * x[k];
        }
        h[j] = v.tanh();
        z += h[j] * net.theta[H * F + j];
    }
    z += 4.0 + if preferred { 0.55 } else { 0. };
    OptionScore {
        links: [0.;LINKS],
        idx: usize::MAX,
        card: upgrade_index(),
        x,
        h,
        z,
        prob: 0.,
        upgrade: true,
    }
}
fn sample(
    net: &Model,
    opts: &mut [OptionScore],
    train: bool,
    rng: &mut Rng,
    grad: &mut [f32],
) -> usize {
    let best = opts
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.z.total_cmp(&b.1.z))
        .unwrap()
        .0;
    if !train || opts.len() == 1 {
        return best;
    }
    let max = opts[best].z;
    let mut sum = 0.;
    for o in opts.iter_mut() {
        o.prob = (o.z - max).exp();
        sum += o.prob;
    }
    let mut r = random(rng) * sum;
    let mut pick = best;
    for (i, o) in opts.iter().enumerate() {
        r -= o.prob;
        if r <= 0. {
            pick = i;
            break;
        }
    }
    // Score-function gradient of the sampled purchase. The simulator RNG stays independent.
    for (i, o) in opts.iter().enumerate() {
        let d = if i == pick { 1. } else { 0. } - o.prob / sum;
        if GROWTH_TRAIN.get().is_some() {
            for (i,x) in o.links.iter().enumerate(){grad[link_start()+i]+=d*x;}
            continue;
        }
        grad[o.card] += d;
        for j in 0..H {
            grad[F * H + j] += d * o.h[j];
            let a = d * net.theta[F * H + j] * (1. - o.h[j] * o.h[j]);
            for k in 0..F {
                grad[j * F + k] += a * o.x[k];
            }
        }
    }
    pick
}
#[derive(Default,Clone)]
struct Memory {
    buy: Option<taverngym::cards::CardId>,
    bad: usize,
    planned: usize,
    blocked: usize,
    tw: usize,
    opponent: bool,
    learned: usize,
    growth: u8,
    opening: Option<Opening>,
}
#[derive(Clone, Serialize)]
struct Opening {
    hero: String,
    gold: i32,
    price: i32,
    life: i32,
    count: usize,
    atk: i32,
    hp: i32,
    buy_card: String,
    buy_atk: i32,
    buy_hp: i32,
    base_upgrade: bool,
}
#[derive(Deserialize)]
struct OpeningModel {
    weights: std::collections::HashMap<String, f64>,
    threshold: f64,
}
impl Opening {
    fn features(&self) -> Vec<(String, f64)> {
        vec![("bias".into(), 1.),
             (format!("hero:{}", self.hero), 1.),
             (format!("card:{}", self.buy_card), 1.),
             ("gold".into(), f64::from(self.gold - 4)),
             ("price".into(), f64::from(self.price - 4)),
             ("life".into(), f64::from(self.life - 35) / 10.),
             ("count".into(), self.count as f64 - 1.),
             ("atk".into(), f64::from(self.atk.min(15) - 3) / 3.),
             ("hp".into(), f64::from(self.hp.min(15) - 3) / 3.),
             ("buy_atk".into(), f64::from(self.buy_atk - 3) / 3.),
             ("buy_hp".into(), f64::from(self.buy_hp - 3) / 3.),
             ("base_upgrade".into(), if self.base_upgrade { 1. } else { 0. })]
    }
}
static OPENING_POLICY: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
static OPENING_MODEL: std::sync::OnceLock<OpeningModel> = std::sync::OnceLock::new();
static TRAINED_RIVALS: std::sync::OnceLock<()> = std::sync::OnceLock::new();
// Only the test seat uses the new guard. Opponents always use the reference policy.
static GROWTH_TEST: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
static GROWTH_RIVALS: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
static GROWTH_TRAIN: std::sync::OnceLock<()> = std::sync::OnceLock::new();

fn engine_profile(id: &str) -> (Races, f32) {
    match id {
        "BG24_003" | "BG32_822" | "BGS_041" | "BG37_011" => (Races::DRAGON, 2.2),
        "BG37_012" | "BG34_Giant_307" => (Races::DRAGON, 1.6),
        "BG26_523" | "BG32_892" | "BG31_871" | "BG34_PreMadeChamp_011" | "BG34_Giant_311"
                | "BG34_Giant_313" => (Races::DEMON, 2.5),
        "BG36_762" | "BG34_PreMadeChamp_013" => (Races::DEMON, 2.1),
        "BG37_007" | "BG34_500" | "BG37_006" => (Races::DEMON, 1.3),
        "BG36_704" | "BG33_893" | "BG34_Giant_318" | "BG34_Giant_319"
                | "BG34_PreMadeChamp_049" => (Races::MURLOC, 2.3),
        "BG22_403" | "BG26_137" => (Races::MURLOC, 1.65),
        "BG34_175" | "BG37_019" | "BG34_Giant_120" | "BG37_Giant_171"
                => (Races::MECH, 2.15),
        "BG34_Giant_677" | "BG37_173" => (Races::MECH, 1.65),
        "BG37_033" | "BG33_826" | "BG34_Giant_327" | "BG34_PreMadeChamp_065"
                => (Races::PIRATE, 2.2),
        "BG33_823" | "BG26_810" | "BG25_032" | "BG33_825" => (Races::PIRATE, 1.35),
        "BG35_431" | "BG37_034" | "BG37_Giant_810" | "BG33_884"
                => (Races::QUILBOAR, 2.5),
        "BG28_583" | "BG37_Giant_815" | "BG35_433" => (Races::QUILBOAR, 1.55),
        "BG37_883" | "BG37_888" | "BG34_Giant_032" | "BG34_Giant_777"
                | "BG37_Giant_835" | "BG34_Giant_006" | "BG28_707" => (Races::ELEMENTAL, 2.3),
        "BG37_015" | "BG37_887" => (Races::ELEMENTAL, 1.3),
        "BG30_129" | "BG34_692" | "BG37_876" | "BG30_124" => (Races::UNDEAD, 1.9),
        "BG34_Giant_609" | "BG37_328" | "BG34_Giant_595" | "BG26_802" => (Races::BEAST, 2.25),
        "BG36_097" | "BG36_106" | "BGFYM_005" | "BG37_Giant_529" => (Races::ABERRATION, 1.9),
        _ => (Races(0), 0.),
    }
}
fn engine_id(card: taverngym::cards::CardId) -> &'static str {
    let d = db().get(card);
    // Golden variants can have a distinct id. Remove the suffix when it follows normal pool naming.
    d.id.strip_suffix("_G").unwrap_or(&d.id)
}
fn growth_bonus(g: &Game, p: usize, card: taverngym::cards::CardId, style: u8, owned: bool) -> f32 {
    #[cfg(specialist_league)]
    if style >= 10 { return specialty(g,p,card,style,owned); }
    if style < 2 || g.turn < 4 { return 0.; }
    let s = &g.players[p];
    let def = db().get(card);
    let (race, strength) = engine_profile(engine_id(card));
    let peers = s.board.iter().filter(|m| m.races.intersects(race)).count();
    let engine = if strength > 0. {
        let bodies = peers.saturating_sub(usize::from(owned && def.races.intersects(race))).min(5);
        (0.70 + 0.23 * bodies as f32) * strength
    } else {
        0.
    };
    let bridge = s.board.iter().filter(|m| {
        let (r, w) = engine_profile(engine_id(m.card));
        w > 0. && r.intersects(def.races)
    }).count().min(3) as f32 * 0.34;
    let general = match engine_id(card) {
        "BG37_Giant_902" | "BG37_318" => 2.2,
        "BG26_ICC_901" | "BG_LOE_077" => {
            let wanted = if engine_id(card) == "BG_LOE_077" { Mech::BATTLECRY } else { Mech::END_OF_TURN };
            let n = s.board.iter().filter(|m| db().get(m.card).mech.has(wanted)).count();
            if n >= 2 { 1.8 } else if n == 1 { 0.6 } else { 0. }
        }
        _ => 0.,
    };
    let danger = if !owned && s.health + s.armor <= 12 && g.turn >= 8 { 0.74 } else { 1. };
    let scale = if style == 2 { 1.0 } else { 1.45 };
    (engine + bridge + general) * danger * scale
}
fn growth_level(g: &Game, p: usize, style: u8) -> f32 {
    if style == 0 { return 0.; }
    let s = &g.players[p];
    let target = match s.tier { 1 => 2, 2 => 5, 3 => 6, 4 => 8, 5 => 10, _ => 99 };
    if g.turn < target { return -0.60; }
    if (s.health + s.armor <= 12 && s.tier >= 3)
        || (s.board.len() < 3 && s.tier >= 3 && g.turn < target + 2) {
        return -1.25;
    }
    let v = if s.tier == 1 { 5. } else if s.tier == 5 { 1.4 } else { 2.5 };
    #[cfg(specialist_league)]
    if style >= 10 { return v + specialist_level(g, p, style); }
    v
}

fn trained_specialist(style: u8) -> bool {
    #[cfg(specialist_league)]
    if style >= 10 { return profile((style as usize - 10) / 10).is_some(); }
    let _ = style;
    false
}

static GUARD: std::sync::OnceLock<()> = std::sync::OnceLock::new();
fn replacement_survives(g: &Game, p: usize, sell: usize, buy: usize) -> bool {
    let card = g.players[p].shop[buy].item.card();
    let sid = g.players[p].shop[buy].sid;
    // Replace the simulator's RNG before applying any effect. No peek at the game's future.
    // Try two independent streams because sales can trigger random Tavern changes.
    for salt in [0x7a133475_u64, 0xcb7a514d] {
        let mut copy = g.clone();
        let seed = salt ^ ((g.turn as u64) << 32) ^ ((sell as u64) << 16) ^ buy as u64;
        copy.rng = Rng::new(seed);
        if copy.apply(p, Action::Sell(sell)).is_err()
            || !copy.needs_action(p)
            || !copy.players[p].pending.is_empty()
        {
            return false;
        }
        let mask = copy.legal_mask(p);
        if !copy.players[p]
            .shop
            .iter()
            .enumerate()
            .any(|(i, b)| mask[Action::Buy(i).encode()] && b.sid == sid && b.item.card() == card)
        {
            return false;
        }
    }
    true
}
fn timewarp_action(
    g: &Game,
    p: usize,
    net: &Model,
    opts: &[(Item, i32)],
    chronum: i32,
    major: bool,
    mode: usize,
    rng: &mut Rng,
    grad: &mut [f32],
    growth: u8,
) -> Option<Action> {
    let s = &g.players[p];
    let mask = g.legal_mask(p);
    let mut a = Vec::new();
    for i in 0..=opts.len() {
        let action = Action::Choose(i);
        if i >= 16 || !mask[action.encode()] {
            continue;
        }
        let mut x = [0.; TW_LEN];
        let mut prior = 0.;
        let mut id = tw_offset() + TW_LEN + db().len();
        if let Some((item, price)) = opts.get(i) {
            let card = item.card();
            id = tw_offset() + TW_LEN + card.idx();
            let data = db().get(card);
            let race = s
                .board
                .iter()
                .filter(|m| m.races.intersects(data.races))
                .count() as f32;
            x = [
                1.,
                *price as f32 / 2.,
                if major { 1. } else { 0. },
                race / 4.,
                data.tier as f32 / 5.,
                (s.health + s.armor) as f32 / 40.,
                (data.atk.max(0) as f32 + data.hp.max(0) as f32).ln_1p() / 4.,
            ];
            prior = 0.64 + 0.95 * (*price as f32) + 0.08 * x[3]
                + growth_bonus(g, p, card, growth, false) * 0.72;
        } else if chronum <= 0 {
            return Some(action);
        }
        let z = prior
            + net.theta[id]
            + (0..TW_LEN)
                .map(|j| net.theta[tw_offset() + j] * x[j])
                .sum::<f32>();
        a.push((action, id, x, z));
    }
    let best = a
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.3.total_cmp(&b.3))?
        .0;
    if mode != 4 || a.len() == 1 || GROWTH_TRAIN.get().is_some() {
        return Some(a[best].0);
    }
    let w: Vec<f32> = a.iter().map(|o| (o.3 - a[best].3).exp()).collect();
    let n = w.iter().sum::<f32>();
    let mut r = random(rng) * n;
    let mut selected = best;
    for (i, &v) in w.iter().enumerate() {
        r -= v;
        if r <= 0. {
            selected = i;
            break;
        }
    }
    for (i, (_, id, x, _)) in a.iter().enumerate() {
        let d = f32::from(i == selected) - w[i] / n;
        grad[*id] += d;
        for j in 0..TW_LEN {
            grad[tw_offset() + j] += d * x[j];
        }
    }
    Some(a[selected].0)
}
fn choose(
    g: &mut Game,
    p: usize,
    net: &Model,
    mode: usize,
    rng: &mut Rng,
    grad: &mut [f32],
    mem: &mut Memory,
) -> Action {
    if mode == 0 {
        return decide(g, p, 2);
    }
    let s = &g.players[p];
    if let Some(Pending::Target {
        options,
        cont: taverngym::state::Continuation::HeroPower { slot, .. },
    }) = s.pending.last()
        && s.powers
            .get(*slot as usize)
            .is_some_and(|hp| db().get(hp.card).id == "BG21_HERO_020p")
    {
        if let Some(i) = options
            .iter()
            .position(|e| !s.board.iter().any(|m| m.eid == *e))
        {
            return Action::Choose(i);
        }
        if g.legal_mask(p)[Action::Cancel.encode()] {
            return Action::Cancel;
        }
    }
    if mode >= 3
        && (if mem.opponent { TRAINED_RIVALS.get().is_some() } else { TW.get().is_some() })
        && let Some(Pending::Timewarp {
            options,
            chronum,
            major,
        }) = s.pending.last()
        && let Some(a) = timewarp_action(g, p, net, options, *chronum, *major, mode, rng, grad, mem.growth)
    {
        mem.tw += 1;
        return a;
    }
    if let Some(top) = s.pending.last() {
        #[cfg(specialist_league)]
        if let Some(a) = activation_target(g,p,mem.growth) { return a; }
        if mem.growth >= 2 && let Pending::Discover { options, .. } = top {
            let mask = g.legal_mask(p);
            if let Some(i) = options.iter().enumerate().filter(|(i, _)| *i < 16 && mask[Action::Choose(*i).encode()])
                .max_by(|(_, a), (_, b)| {
                    let estimate = |x: &Item| match x {
                        Item::Minion(m) => encode(net, g, p, m, 0, false).z
                            + growth_bonus(g, p, m.card, mem.growth, false),
                        Item::Spell {card, ..} => 2.1 + db().get(*card).tier as f32 * 0.38,
                    };
                    estimate(a).total_cmp(&estimate(b))
                }).map(|(i, _)| i) {
                return Action::Choose(i);
            }
        }
        return bot::choose_action(g, p);
    }
    let mask = g.legal_mask(p);
    let ok = |a: Action| mask[a.encode()];
    if let Some(c) = mem.buy.take() {
        if let Some(i) = s
            .shop
            .iter()
            .enumerate()
            .position(|(i, b)| b.item.card() == c && ok(Action::Buy(i)))
        {
            return Action::Buy(i);
        }
        mem.bad += 1;
    }
    let a = bot::choose_action(g, p);
    let s = &g.players[p];
    if let Action::HeroPower(i) = a
        && s.powers
            .get(i)
            .is_some_and(|hp| db().get(hp.card).id == "BG21_HERO_020p")
        && !s
            .shop
            .iter()
            .any(|x| matches!(&x.item,Item::Minion(m) if !m.races.is_none()))
        && ok(Action::EndTurn)
    {
        return Action::EndTurn;
    }
    if s.actions_this_turn >= 56
        && ok(Action::EndTurn)
        && !matches!(a, Action::Play { .. } | Action::Magnetize { .. })
    {
        return Action::EndTurn;
    }
    let normal = matches!(
        a,
        Action::Refresh | Action::EndTurn | Action::Sell(_) | Action::Buy(_)
    );
    if !(normal || mode >= 3 && a == Action::Upgrade) {
        return a;
    }
    let full = s.board.len() >= g.cfg.board_size;
    if s.actions_this_turn >= 50 && full && ok(Action::EndTurn) {
        return Action::EndTurn;
    }
    let mut weak = None;
    if full {
        weak = s
            .board
            .iter()
            .enumerate()
            .filter(|(i, _)| ok(Action::Sell(*i)))
            .map(|(i, b)| {
                let mut o = encode(net, g, p, b, i, true);
                o.z += growth_bonus(g, p, b.card, mem.growth, true);
                o
            })
            .min_by(|a, b| a.z.total_cmp(&b.z));
        if let Some(w) = &weak {
            if s.hand.iter().any(|h|matches!(&h.item,Item::Minion(m) if m.triple_reward||encode(net,g,p,m,0,false).z
                + if trained_specialist(mem.growth) { growth_bonus(g,p,m.card,mem.growth,false) } else { 0. } >w.z+0.5)){return Action::Sell(w.idx)}
        }
    }
    let mut options = Vec::with_capacity(8);
    for (i, slot) in s.shop.iter().enumerate() {
        if !ok(Action::Buy(i)) {
            continue;
        }
        if let Item::Minion(m) = &slot.item {
            let mut o = encode(net, g, p, m, i, false);
            o.z += growth_bonus(g, p, m.card, mem.growth, false);
            if !full
                || o.x[9] > 0.
                || weak
                    .as_ref()
                    .is_some_and(|w| o.z > w.z + 0.38 && s.gold >= g.minion_price(p))
            {
                if mode >= 3
                    && !mem.opponent
                    && GUARD.get().is_some()
                    && full
                    && o.x[9] < 0.5
                    && !replacement_survives(g, p, weak.as_ref().unwrap().idx, i)
                {
                    mem.blocked += 1;
                    continue;
                }
                options.push(o);
            }
        }
    }
    if mode >= 3 && ok(Action::Upgrade) && !options.is_empty()
        && (mem.growth >= 2 || !s.board.is_empty()) {
        let mut level = upgrade_option(net, g, p, a == Action::Upgrade);
        level.z += growth_level(g, p, mem.growth);
        options.push(level);
    } else if a == Action::Upgrade {
        return a;
    }
    if !options.is_empty() {
        if options.len() > 1 {
            mem.learned += 1;
        }
        let sel = sample(
            net,
            &mut options,
            mode == 4 && g.turn>=5,
            rng,
            grad,
        );
        let mut sel = sel;
        if mode == 3 && !mem.opponent && mem.opening.is_none() && g.turn == 2 && s.tier == 1 && !full
            && let Some(level) = options.iter().position(|x| x.upgrade)
            && let Some(buy) = options.iter().enumerate().filter(|(_, x)| !x.upgrade)
                                 .max_by(|(_, a), (_, b)| a.z.total_cmp(&b.z)).map(|(i, _)| i)
        {
            let buy = if sel != level { sel } else { buy };
            let Item::Minion(chosen) = &s.shop[options[buy].idx].item else { unreachable!() };
            let row = Opening {
                hero: s.hero.map(|h| db().get(h).id.clone()).unwrap_or_default(),
                gold: s.gold as i32, price: g.upgrade_price(p) as i32, life: s.health+s.armor,
                count: s.board.len(), atk: s.board.iter().map(|m| m.atk).sum(),
                hp: s.board.iter().map(|m| m.hp).sum(),
                buy_card: db().get(chosen.card).id.clone(),
                buy_atk: chosen.atk, buy_hp: chosen.hp, base_upgrade: sel == level,
            };
            match OPENING_POLICY.get().copied().unwrap_or(0) {
                1 => sel = level,
                2 => sel = buy,
                3 => {
                    let model = OPENING_MODEL.get().unwrap();
                    let score: f64 = row.features().iter()
                        .map(|(k, v)| model.weights.get(k).copied().unwrap_or(0.) * v).sum();
                    sel = if score > model.threshold { level } else { buy };
                }
                _ => {}
            }
            mem.opening = Some(row);
        }
        let o = &options[sel];
        if o.upgrade {
            return Action::Upgrade;
        }
        if full && o.x[9] < 0.5 {
            mem.planned += 1;
            mem.buy = Some(s.shop[o.idx].item.card());
            return Action::Sell(weak.unwrap().idx);
        }
        return Action::Buy(o.idx);
    }
    if matches!(a,Action::Buy(i) if matches!(s.shop[i].item,Item::Spell{..})) {
        return a;
    }
    if full
        && matches!(
            a,
            Action::Sell(_) | Action::Buy(_) | Action::EndTurn | Action::Refresh
        )
    {
        if let Some((i, _)) = s
            .shop
            .iter()
            .enumerate()
            .filter(|(i, b)| ok(Action::Buy(*i)) && matches!(b.item, Item::Spell { .. }))
            .max_by_key(|(_, b)| db().get(b.item.card()).tier)
        {
            return Action::Buy(i);
        }
        if s.gold > 3 && ok(Action::Refresh) {
            return Action::Refresh;
        }
        if ok(Action::EndTurn) {
            return Action::EndTurn;
        }
    }
    a
}
#[derive(Default, Serialize)]
struct Row {
    seed: u64,
    place: u8,
    n: usize,
    rejected: usize,
    multi: usize,
    searches: usize,
    changes: usize,
    cycles: usize,
    late_swaps: usize,
    chains: usize,
    interrupted: usize,
    alternatives: usize,
    miss: usize,
    tw: usize,
    planned: usize,
    blocked: usize,
    upgrades: usize,
    turn2_tier: usize,
    opening: Option<Opening>,
    turn4_tier: usize,
    turn8_tier: usize,
    streak: usize,
    empty: usize,
    limit: usize,
    spare: usize,
    #[cfg(specialist_league)]
    #[serde(skip_serializing_if="Vec::is_empty")]
    rivals: Vec<[usize;6]>,
    #[cfg(specialist_league)]
    #[serde(skip_serializing_if="Vec::is_empty")]
    lineups: Vec<serde_json::Value>,
    boards: Vec<[i64; 5]>,
}
include!("branches.rs");
#[cfg(specialist_league)]
include!("specialists.rs");
fn game(net: &Model, seed: u64, mode: usize, grad: &mut [f32], trace: bool) -> Row {
    let p = seed as usize % 8;
    let mut g = Game::new(seed, RulesConfig::default());
    let mut rng = Rng::new(seed ^ 0x1776aacc);
    let mut mem = Memory { growth: GROWTH_TEST.get().copied().unwrap_or(0), ..Memory::default() };
    let mut row = Row {
        seed,
        ..Default::default()
    };
    let mut log = vec![];
    #[cfg(specialist_league)]
    let mut last_recruit = [0; 8];
    #[cfg(specialist_league)]
    let mut activity = [EffectActivity::default(); 8];
    for _ in 0..1000 {
        if g.is_over() || g.stopped_reason.is_some() {
            break;
        }
        for j in 0..8 {
            if !g.needs_action(j) {
                continue;
            }
            #[cfg(specialist_league)]
            { last_recruit[j] = g.turn; }
            if j != p {
                #[cfg(specialist_league)]
                if let Some(frozen) = SPECIALISTS.get() {
                    specialist_turn(&mut g, j, (j+8-p)%8, seed, frozen, &mut activity[j]);
                    continue;
                }
                opponent(&mut g, j, (j + 8 - p) % 8, seed);
                continue;
            }
            let t = g.turn;
            let mut refresh = 0;
            mem.buy = None;
            let mut searches=0;
            let mut route=Route::default();
            let mut cooldown=0;
            let enabled=t>=5 && (mode==4 || mode==3 && net.theta[plan_start()..].iter().any(|x| *x!=0.));
            for _ in 0..200 {
                if g.turn != t || !g.needs_action(p) {
                    break;
                }
                if g.auto_claim_buddy(p) {
                    continue;
                }
                let mut forced=None;
                if !route.steps.is_empty() && g.players[p].pending.is_empty() {
                    forced=route.next(&g,p);
                    if forced.is_none() {
                        route=Route::default();
                        row.interrupted+=1;
                    }
                }
                let locked=mem.buy.is_some();
                let mut a=forced.unwrap_or_else(||choose(&mut g,p,net,if mode>=3 {3} else {mode},&mut rng,grad,&mut mem));
                let mut planned=forced.is_some();
                if cooldown>0 {cooldown-=1;}
                else if enabled && !planned && !locked && searches < if t>=9 {3} else {2}
                    && g.players[p].hand_page==0 && g.players[p].pending.is_empty()
                    && g.players[p].actions_this_turn<40
                    && matches!(a,Action::Buy(_)|Action::Sell(_)|Action::Play{..}|Action::Refresh|Action::Upgrade|Action::Activate(_)|Action::EndTurn)
                    && let Some((mut selected,alternative))=branch_choice(&g,p,net,a,&mem,mode==4,&mut rng,grad) {
                    searches+=1;
                    row.searches+=1;
                    cooldown=1;
                    if alternative && let Some(first)=selected.next(&g,p) {
                        row.alternatives+=1;
                        row.changes+=usize::from(first!=a);
                        mem.buy=None;
                        a=first;
                        planned=!selected.steps.is_empty();
                        route=selected;
                    }
                }
                row.n += 1;
                row.upgrades += usize::from(a == Action::Upgrade);
                let pl = &g.players[p];
                if a == Action::Refresh {
                    refresh += 1;
                    if refresh == 5 {
                        row.streak += 1
                    }
                } else {
                    refresh = 0
                }
                if a == Action::EndTurn {
                    row.boards.push([t as i64, pl.tier as i64, i64::from(pl.health + pl.armor),
                        pl.board.iter().map(|m| i64::from(m.atk) + i64::from(m.hp)).sum(),
                        pl.board.iter().map(|m| i64::from(m.atk.max(m.hp))).max().unwrap_or(0)]);
                    if t == 2 {
                        row.turn2_tier = pl.tier as usize;
                    }
                    if t == 4 {
                        row.turn4_tier = pl.tier as usize;
                    }
                    if t == 8 {
                        row.turn8_tier = pl.tier as usize;
                    }
                    if pl.board.is_empty() && t >= 3 {
                        row.empty += 1
                    }
                    if pl.actions_this_turn >= 42 {
                        row.limit += 1
                    }
                    if pl.board.len() < 7
                        && pl.gold >= 3
                        && pl.shop.iter().enumerate().any(|(i, b)| {
                            matches!(b.item, Item::Minion(_))
                                && g.legal_mask(p)[Action::Buy(i).encode()]
                        })
                    {
                        row.spare += 1
                    }
                }
                if trace {
                    let name = |id| db().get(id).name_zh.clone();
                    let act = match a {
                        Action::Buy(i) => format!("买 {}", name(pl.shop[i].item.card())),
                        Action::Sell(i) => format!("卖 {}", name(pl.board[i].card)),
                        Action::Play { hand, .. } => {
                            format!("打出 {}", name(pl.hand[hand].item.card()))
                        }
                        Action::Upgrade => format!("升至 {} 本", pl.tier + 1),
                        Action::Refresh => "刷新".into(),
                        Action::EndTurn => "结束".into(),
                        Action::Freeze => "冻结".into(),
                        Action::Magnetize { .. } => "磁力合体".into(),
                        Action::Activate(_) => "发动随从".into(),
                        Action::NextHandPage => "切换手牌".into(),
                        Action::Cancel => "取消".into(),
                        Action::Move { .. } => "调整站位".into(),
                        Action::HeroPower(_) => "英雄技能".into(),
                        Action::Choose(i) => match pl.pending.last() {
                            Some(Pending::Timewarp { options, .. }) => options
                                .get(i)
                                .map(|v| format!("时空扭曲 · {}", name(v.0.card())))
                                .unwrap_or("离开时空扭曲".into()),
                            Some(Pending::Discover { options, .. }) => {
                                format!("发现 {}", name(options[i].card()))
                            }
                            _ => format!("选择第 {} 项", i + 1),
                        },
                        _ => format!("{a:?}"),
                    };
                    log.push(json!({"turn":t,"life":pl.health+pl.armor,"gold":pl.gold,"tier":pl.tier,"action":act,"hero":pl.hero.map(name),"board":if a==Action::EndTurn{pl.board.iter().map(|m|(name(m.card),m.atk,m.hp,m.golden)).collect::<Vec<_>>()}else{vec![]}}));
                }
                if g.apply(p, a).is_err() {
                    route=Route::default();
                    row.rejected += 1;
                    let fallback = if g.players[p].pending.is_empty() {
                        Action::EndTurn
                    } else {
                        Action::Choose(0)
                    };
                    if g.apply(p, fallback).is_err() {
                        break;
                    }
                }
                else if planned && route.steps.is_empty() {
                    row.chains+=1;
                    row.cycles+=usize::from(route.cycle);
                    row.late_swaps+=usize::from(route.swap && !route.cycle && t>=9);
                    route=Route::default();
                }
                if g.players[p].ended_turn || !g.players[p].alive {
                    break;
                }
            }
        }
    }
    assert!(g.is_over() && g.stopped_reason.is_none(), "seed {seed}");
    #[cfg(specialist_league)]
    if SPECIALISTS.get().is_some() && mode==3 {row.rivals=rival_rows(&g,p,seed);}
    #[cfg(specialist_league)]
    if AUDIT_LINEUPS.get().is_some() && mode==3 {
        row.lineups = audit_lineups(&g, p, seed, &last_recruit, &activity);
    }
    row.opening = mem.opening.take();
    row.place = g.players[p].placement;
    assert!((1..=8).contains(&row.place));
    row.multi = mem.learned;
    row.miss = mem.bad;
    row.tw = mem.tw;
    row.planned = mem.planned;
    row.blocked = mem.blocked;
    if trace {
        fs::write(
            format!("trace-{seed}.json"),
            serde_json::to_vec(&json!({"game":row,"log":log})).unwrap(),
        )
        .unwrap();
    }
    row
}
fn games(net: &Model, start: u64, n: usize, mode: usize) -> (Vec<Row>, Vec<f32>) {
    games_with_workers(net, start, n, mode, WORKERS)
}
fn games_with_workers(net: &Model, start: u64, n: usize, mode: usize, workers: usize) -> (Vec<Row>, Vec<f32>) {
    assert!(workers > 0);
    let mut rows = vec![];
    let mut grad = vec![0.; net.theta.len()];
    thread::scope(|scope| {
        let jobs: Vec<_> = (0..workers)
            .map(|k| {
                thread::Builder::new()
                    .stack_size(16 << 20)
                    .spawn_scoped(scope, move || {
                        let mut acc = vec![0.; net.theta.len()];
                        let mut buf = acc.clone();
                        let mut rr = vec![];
                        for i in (k..n).step_by(workers) {
                            buf.fill(0.);
                            let row = game(net, start + i as u64, mode, &mut buf, false);
                            if mode == 2 || mode == 4 {
                                // Paired frozen-policy result on the same opening is independent of sampled actions.
                                let reference=game(net,start+i as u64,5,&mut [],false);
                                let adv=(utility(reference.place)-utility(row.place))/0.5;
                                for (d, x) in acc.iter_mut().zip(&buf) {
                                    *d += adv * x;
                                }
                            }
                            rr.push(row)
                        }
                        (rr, acc)
                    })
                    .unwrap()
            })
            .collect();
        for job in jobs {
            let (rs, gg) = job.join().unwrap();
            rows.extend(rs);
            for (d, x) in grad.iter_mut().zip(gg) {
                *d += x;
            }
        }
    });
    rows.sort_by_key(|r| r.seed);
    (rows, grad)
}
fn mean(r: &[Row]) -> f32 {
    r.iter().map(|a| a.place as usize).sum::<usize>() as f32 / r.len() as f32
}
static LEAGUE: std::sync::OnceLock<Vec<Model>> = std::sync::OnceLock::new();
fn opponent(g: &mut Game, j: usize, rel: usize, seed: u64) {
    let Some(pool) = LEAGUE.get() else {
        bot::play_turn(g, j);
        return;
    };
    let model = &pool[(rel - 1 + (seed as usize / 8) % 7) % 7];
    let mut mem = Memory {
        opponent: true,
        growth: match GROWTH_RIVALS.get().copied().unwrap_or(0) {
            1 => [1, 2, 2, 3, 3, 2, 1][(rel - 1 + (seed as usize / 8) % 7) % 7],
            2 => [1, 2, 2, 3, 0, 0, 0][(rel - 1 + (seed as usize / 8) % 7) % 7],
            _ => 0,
        },
        ..Memory::default()
    };
    let mut rng = Rng::new(1);
    let t = g.turn;
    for _ in 0..200 {
        if !g.needs_action(j) || g.turn != t {
            break;
        }
        if g.auto_claim_buddy(j) {
            continue;
        }
        let mode = if TRAINED_RIVALS.get().is_some() || STRONG.get().is_some() && model.batch > 160 {
            3
        } else {
            1
        };
        let a = choose(g, j, model, mode, &mut rng, &mut [], &mut mem);
        assert!(
            g.apply(j, a).is_ok(),
            "opponent rejection seed {seed} seat {j}"
        );
        if g.players[j].ended_turn || !g.players[j].alive {
            break;
        }
    }
}
static STRONG: std::sync::OnceLock<()> = std::sync::OnceLock::new();
static RISK: std::sync::OnceLock<()> = std::sync::OnceLock::new();
fn utility(place:u8)->f32 {
    1. - 0.5 * (f32::from(place==1)+f32::from(place<=4))
}
#[cfg(not(live_overlay))]
fn main() {
    let cfg = RulesConfig::default();
    assert_eq!(taverngym::GAME_VERSION, PATCH);
    assert!(cfg.timewarp_enabled && cfg.timewarp_turns == [6, 9]);
    fs::create_dir_all("models").unwrap();
    assert_eq!(Model::init().theta.len(), weights_len());
    let now = Instant::now();
    let args: Vec<_> = std::env::args().collect();
    #[cfg(specialist_league)]
    if let Some(path) = args.iter().find_map(|a| a.strip_prefix("--specialist-profiles=")) {
        assert!(args.iter().any(|a| a == "--specialists"));
        let profiles: Vec<Option<SpecialistProfile>> = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(profiles.len(), 7);
        for cfg in profiles.iter().flatten() {
            if let Some(e) = &cfg.effects { e.validate(); }
            assert!([cfg.core,cfg.link,cfg.retain,cfg.pivot,cfg.level,cfg.economy,cfg.search]
                .iter().all(|x| x.is_finite() && *x >= 0. && *x <= 5.));
        }
        SPECIALIST_PROFILES.set(profiles).ok().unwrap();
    }
    #[cfg(specialist_league)]
    if args.iter().any(|a| a == "--audit-lineups") {
        assert!(args[1] == "eval" && args.iter().any(|a| a == "--upgrade"));
        AUDIT_LINEUPS.set(()).unwrap();
    }
    if args.len() < 3 {
        println!(
            "ranker train END_BATCH [checkpoint] [--league] | eval MODEL_OR_base START N OUT [--league] | trace MODEL SEED [--league]"
        );
        return;
    }
    if args.iter().any(|a|a=="--specialists") {
        #[cfg(not(specialist_league))]
        panic!("specialist league requires league.exe");
        #[cfg(specialist_league)] {
            for &cid in CORES.iter().chain(SUPPORT.iter()).flat_map(|cards|cards.iter()) {
                assert!(db().find(cid).is_some(), "missing specialist card {cid}");
            }
            let frozen=Model::load("models/growth-b3752.json");
            assert_eq!(frozen.batch,3752);
            assert!(SPECIALISTS.set(frozen).is_ok());
        }
    }
    for switch in &args {
        match switch.as_str() {
            "--turn2-level" => OPENING_POLICY.set(1).unwrap(),
            "--turn2-buy" => OPENING_POLICY.set(2).unwrap(),
            "--trained-rivals" => TRAINED_RIVALS.set(()).unwrap(),
            "--growth-train" => GROWTH_TRAIN.set(()).unwrap(),
            _ if switch.starts_with("--growth-test=") => {
                let style: u8 = switch["--growth-test=".len()..].parse().unwrap();
                assert!(style <= 3);
                GROWTH_TEST.set(style).unwrap();
            }
            _ if switch.starts_with("--growth-rivals=") => {
                let style: u8 = switch["--growth-rivals=".len()..].parse().unwrap();
                assert!((1..=2).contains(&style));
                GROWTH_RIVALS.set(style).unwrap();
            }
            _ if switch.starts_with("--opening-model=") => {
                OPENING_POLICY.set(3).unwrap();
                let path = switch.strip_prefix("--opening-model=").unwrap();
                let fit = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                OPENING_MODEL.set(fit).ok().expect("one opening model");
            }
            _ => {}
        }
    }
    if args.iter().any(|s| s == "--timewarp") {
        assert!(TW.set(()).is_ok());
    }
    if args.iter().any(|s| s == "--risk") {
        assert!(RISK.set(()).is_ok());
    }
    if args.iter().any(|s| s == "--strong") {
        assert!(STRONG.set(()).is_ok());
    }
    if args.iter().any(|s| s == "--league" || s == "--strong" || s == "--trained-rivals") {
        assert!(
            LEAGUE
                .set(
                    if TRAINED_RIVALS.get().is_some() {
                        ["timewarp-b0296", "timewarp-b0304", "timewarp-b0312", "timewarp-b0320",
                         "timewarp-b0328", "timewarp-b0296", "timewarp-b0304"]
                    } else if STRONG.get().is_some() {
                        [
                            "b0160",
                            "b0184",
                            "b0192",
                            "b0216",
                            "b0232",
                            "guard-b0216",
                            "guard-b0232",
                        ]
                    } else {
                        ["init", "b0016", "b0040", "b0072", "b0104", "b0136", "b0160"]
                    }
                    .iter()
                    .map(|id| if *id == "init" {
                        Model::init()
                    } else {
                        Model::load(&format!("models/{id}.json"))
                    })
                    .collect()
                )
                .is_ok()
        );
    }
    if args.iter().any(|s| s == "--guard") {
        assert!(GUARD.set(()).is_ok());
    }
    assert!(GROWTH_RIVALS.get().is_none() || TRAINED_RIVALS.get().is_some());
    match args[1].as_str() {
        "train" => {
            let mut net = if args.len() > 3 {
                Model::load(&args[3])
            } else {
                Model::init()
            };
            if net.avg>1. {net.avg=0.65;}
            let end: usize = args[2].parse().unwrap();
            assert!(end <= 100_000);
            if GROWTH_TRAIN.get().is_some() {
                assert!(GROWTH_TEST.get() == Some(&2) && GROWTH_RIVALS.get().is_some());
                if !args.iter().any(|s| s == "--keep-optimizer") {
                    net.m[..tw_offset()].fill(0.);
                    net.v[..tw_offset()].fill(0.);
                }
            }
            let default_arena = if GROWTH_TRAIN.get().is_some() { 32_000_000 } else if TRAINED_RIVALS.get().is_some() { 22_000_000 } else { 13_000_000 };
            let seed_arg = |prefix: &str, default: u64| {
                args.iter().find_map(|arg| arg.strip_prefix(prefix))
                    .map_or(default, |value| value.parse().unwrap())
            };
            let arena = seed_arg("--training-seed=", default_arena);
            let development = seed_arg("--dev-seed=", arena + 600_000);
            let save_every = usize::try_from(seed_arg("--save-every=", 8)).unwrap();
            assert!(save_every > 0);
            while net.batch < end {
                let start = arena + net.batch as u64 * BATCH as u64;
                let (rows, grad) = games(&net, start, BATCH, 4);
                assert!(rows.iter().all(|r| r.rejected==0), "illegal training action");
                println!("routes {} {} {} {} {} {} {}",rows.iter().map(|r|r.searches).sum::<usize>(),
                    rows.iter().map(|r|r.alternatives).sum::<usize>(),rows.iter().map(|r|r.chains).sum::<usize>(),
                    rows.iter().map(|r|r.cycles).sum::<usize>(), rows.iter().map(|r|r.late_swaps).sum::<usize>(),
                    rows.iter().map(|r|r.interrupted).sum::<usize>(),rows.iter().map(|r|r.rejected).sum::<usize>());
                net.update(
                    &grad,
                    rows.iter().map(|r| utility(r.place)).sum::<f32>() / rows.len() as f32,
                );
                if net.batch % save_every == 0 || net.batch == end {
                    net.save();
                    if args.iter().any(|a|a=="--skip-dev") {continue;}
                    let (val, _) = games_with_workers(&net, development, 1024, 3, 1);
                    println!(
                        "{} | {:.5} | {:.5} | {} | {} | {:.1}s",
                        net.batch,
                        mean(&rows),
                        val.iter().map(|r| utility(r.place)).sum::<f32>() / val.len() as f32,
                        val.iter().filter(|r| r.place == 8).count(),
                        val.iter().map(|r| r.rejected).sum::<usize>(),
                        now.elapsed().as_secs_f32()
                    );
                }
            }
        }
        "eval" => {
            let net = if ["base", "init"].contains(&args[2].as_str()) {
                Model::init()
            } else {
                Model::load(&args[2])
            };
            let (r, _) = games_with_workers(
                &net,
                args[3].parse().unwrap(),
                args[4].parse().unwrap(),
                if args[2] == "base" {
                    0
                } else if args.iter().any(|a| a == "--upgrade") {
                    3
                } else {
                    1
                },
                1,
            );
            println!(
                "{} {:.4} {} rejects {:.1}s",
                args[2],
                mean(&r),
                r.iter().map(|x| x.rejected).sum::<usize>(),
                now.elapsed().as_secs_f32()
            );
            fs::write(&args[5], serde_json::to_vec(&r).unwrap()).unwrap();
        }
        "trace" => {
            let net = Model::load(&args[2]);
            game(
                &net,
                args[3].parse().unwrap(),
                if args.iter().any(|a| a == "--upgrade") {
                    3
                } else {
                    1
                },
                &mut [],
                true,
            );
        }
        _ => panic!("unknown command"),
    }
}
