// Compare up to five legal first moves, then follow the frozen policy on each
// independent copy. Only the chosen first move is applied to the real game.
fn branch_choice(g:&Game,p:usize,net:&Model,base:Action,mem:&Memory,train:bool,
                 rng:&mut Rng,grad:&mut [f32])->Option<Action> {
    let s=&g.players[p];
    let mask=g.legal_mask(p);
    let mut actions=vec![base];
    let mut add=|a:Action| {
        if actions.len()<5 && mask[a.encode()] && !actions.contains(&a) {actions.push(a);}
    };
    for i in 0..s.board.len() { add(Action::Activate(i)); }
    add(Action::Upgrade);
    if s.board.len()>=6 && !s.hand.is_empty() {
        if let Some((i,_))=s.board.iter().enumerate().filter(|(i,_)|mask[Action::Sell(*i).encode()])
            .min_by_key(|(_,m)|m.atk+m.hp) { add(Action::Sell(i)); }
    }
    add(Action::Refresh);
    let mut buys:Vec<_>=s.shop.iter().enumerate().filter(|(i,_)|mask[Action::Buy(*i).encode()])
        .map(|(i,b)| (i,match &b.item {
            Item::Minion(m)=>encode(net,g,p,m,i,false).z,
            Item::Spell{card,..}=>2.1+db().get(*card).tier as f32*0.38
        })).collect();
    buys.sort_by(|a,b|b.1.total_cmp(&a.1));
    for (i,_) in buys {add(Action::Buy(i));}
    if actions.len()<2 {return None;}
    let seed=rng.next_u64();
    let stats=|game:&Game| {
        let player=&game.players[p];
        player.board.iter().map(|m| (m.atk as f32+m.hp as f32).max(0.).sqrt()).sum::<f32>()
    };
    let before=stats(g);
    let mut routes=Vec::new();
    for a in actions {
        let mut copy=g.clone();
        copy.rng=Rng::new(seed);
        let mut policy_rng=Rng::new(seed^0x928357);
        let mut memory=mem.clone();
        if a!=base {memory.buy=None;}
        let mut next=a;
        let mut valid=true;
        let mut plays=0.;
        for step in 0..5 {
            if copy.turn!=g.turn || !copy.needs_action(p) { break; }
            if step>0 {
                if copy.auto_claim_buddy(p) {continue;}
                next=choose(&mut copy,p,net,3,&mut policy_rng,&mut [],&mut memory);
            }
            if next==Action::EndTurn { break; }
            if matches!(next,Action::Play{..}) {plays+=1.;}
            if copy.apply(p,next).is_err() {valid=false;break;}
        }
        if !valid || copy.turn!=g.turn || memory.bad>mem.bad {continue;}
        let after=&copy.players[p];
        let power=((stats(&copy)-before)/8.).clamp(-2.,2.);
        let gold=(after.gold as f32-s.gold as f32)/5.;
        let level=after.tier as f32-s.tier as f32;
        let low=s.health+s.armor<=15;
        let x:[f32;PLAN]=[
            f32::from(a==base),f32::from(matches!(a,Action::Buy(_))),
            f32::from(matches!(a,Action::Sell(_))),f32::from(a==Action::Refresh),
            f32::from(a==Action::Upgrade),f32::from(matches!(a,Action::Activate(_))),
            power,gold,level,(after.hand.len() as f32-s.hand.len() as f32)/3.,
            (after.board.len() as f32-s.board.len() as f32)/3.,plays/3.,
            power*f32::from(low),level*f32::from(low),gold*f32::from(g.turn>=9),
            f32::from(!after.pending.is_empty())];
        let score=0.85*x[0]+x.iter().zip(&net.theta[plan_start()..]).map(|(v,w)|v*w).sum::<f32>();
        routes.push((a,x,score));
    }
    if routes.len()<2 || routes[0].0!=base {return None;}
    let best=routes.iter().enumerate().max_by(|a,b|a.1.2.total_cmp(&b.1.2))?.0;
    if !train {return Some(routes[best].0);}
    let weights:Vec<_>=routes.iter().map(|r|(r.2-routes[best].2).exp()).collect();
    let total=weights.iter().sum::<f32>();
    let mut draw=random(rng)*total;
    let pick=weights.iter().position(|w|{draw-=w;draw<=0.}).unwrap_or(best);
    for (i,(_,x,_)) in routes.iter().enumerate() {
        let delta=f32::from(i==pick)-weights[i]/total;
        for (d,v) in grad[plan_start()..].iter_mut().zip(x) {*d+=delta*v;}
    }
    Some(routes[pick].0)
}
