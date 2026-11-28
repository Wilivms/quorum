use kaspa_consensus_core::blockstatus::BlockStatus;
use kaspa_consensus_core::tx::{CovenantBinding, Transaction, TransactionId, TransactionOutpoint, TransactionOutput, UtxoEntry};
use kaspa_hashes::Hash;
use quorum_tests::*;
use silverscript_abi::ArtifactValue;

const KAS: i64 = 100_000_000;

const INITIAL: VaultState = VaultState {
    senior_principal: 300 * KAS,
    junior_principal: 150 * KAS,
    senior_shares: 300 * KAS,
    junior_shares: 150 * KAS,
    exposure: 0,
    qsen_cov: QSEN,
    qjun_cov: QJUN,
    unproven_open: 0,
};

#[derive(Clone)]
struct V {
    outpoint: TransactionOutpoint,
    state: VaultState,
    policy: VaultPolicy,
    value: u64,
}

#[derive(Clone)]
struct Tok {
    outpoint: TransactionOutpoint,
    state: ShareState,
    cov: [u8; 32],
}


fn alice() -> secp256k1::Keypair {
    keypair(21)
}

fn v_entry(v: &V) -> UtxoEntry {
    UtxoEntry::new(v.value, script_public_key_of(&vault_real(&v.state, &v.policy)), 0, false, Some(Hash::from_bytes(VAULT_COV)))
}

fn v_out(s: &VaultState, p: &VaultPolicy, value: u64, auth: u16) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&vault_real(s, p)), Some(CovenantBinding::new(auth, Hash::from_bytes(VAULT_COV))))
}

fn tok_entry(t: &Tok) -> UtxoEntry {
    share_entry(&t.state, t.cov)
}


struct World {
    e: Env,
    v: V,
    sen_reserve: Tok,
    jun_reserve: Tok,
    alice_sen: Tok,
    router: RouterUtxo,
}

async fn world(policy: VaultPolicy, coinbase_blocks: usize) -> World {
    world_with(policy, coinbase_blocks, 450 * KAS as u64).await
}

async fn world_with(policy: VaultPolicy, coinbase_blocks: usize, value: u64) -> World {
    set_cp_period(3);
    let v = V { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x81; 32]), 0), state: INITIAL, policy, value };
    let sen_reserve = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x82; 32]), 0), state: ShareState { amount: 1_000_000 * KAS, owner: VAULT_COV, scheme: 4 }, cov: QSEN };
    let jun_reserve = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x83; 32]), 0), state: ShareState { amount: 1_000_000 * KAS, owner: VAULT_COV, scheme: 4 }, cov: QJUN };
    let alice_sen = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x84; 32]), 0), state: ShareState { amount: 50 * KAS, owner: xonly(&alice()), scheme: 0 }, cov: QSEN };
    let extra = vec![
        (v.outpoint, v_entry(&v)),
        (sen_reserve.outpoint, tok_entry(&sen_reserve)),
        (jun_reserve.outpoint, tok_entry(&jun_reserve)),
        (alice_sen.outpoint, tok_entry(&alice_sen)),
    ];
    let mut e = env_extra(40, None, extra).await;
    let mut router = create_router(&mut e, miner_xonly()).await;
    if coinbase_blocks > 0 {
        feed_router(&mut e, &mut router, coinbase_blocks).await;
    }
    for b in [3, 5, 7, 10, 14] {
        let w = e.witness(b);
        e.accept(&w).await;
    }
    World { e, v, sen_reserve, jun_reserve, alice_sen, router }
}

fn share_bytes() -> (Vec<u8>, Vec<u8>) {
    template_bytes(&share_at(&any_share()))
}

fn deposit_tx(w: &World, tranche: i64, amount: i64, shares: i64) -> (Transaction, VaultState) {
    let (reserve, sv_cov) = if tranche == 0 { (&w.sen_reserve, QSEN) } else { (&w.jun_reserve, QJUN) };
    let mut next = w.v.state;
    if tranche == 0 {
        next.senior_principal += amount;
        next.senior_shares += shares;
    } else {
        next.junior_principal += amount;
        next.junior_shares += shares;
    }
    let depositor = xonly(&alice());
    let (pre, suf) = share_bytes();
    let vault_args = vec![
        ArtifactValue::Int(tranche),
        ArtifactValue::Int(amount),
        ArtifactValue::Bytes(depositor.to_vec()),
        ArtifactValue::Int(1),
        ArtifactValue::Int(1),
        ArtifactValue::Int(2),
        ArtifactValue::Bytes(pre),
        ArtifactValue::Bytes(suf),
    ];
    let reserve_next = ShareState { amount: reserve.state.amount - shares, ..reserve.state };
    let holder = ShareState { amount: shares, owner: depositor, scheme: 0 };
    let token_args = transfer_args(&[reserve_next, holder], vec![0u8]);
    let inputs = vec![
        (w.v.outpoint, spk_with_redeem(&vault_real(&w.v.state, &w.v.policy), "deposit", &vault_args), 400u16),
        (reserve.outpoint, spk_with_redeem(&share_at(&reserve.state), "transfer", &token_args), 300),
        (w.e.funder, vec![], 1),
    ];
    let entries = vec![v_entry(&w.v), tok_entry(reserve), UtxoEntry::new(w.e.funder_value, anyone(), 0, false, None)];
    let outputs = vec![
        v_out(&next, &w.v.policy, w.v.value + amount as u64, 0),
        share_output(&reserve_next, sv_cov, 1, SHARE_UTXO_VALUE),
        share_output(&holder, sv_cov, 1, SHARE_UTXO_VALUE),
        TransactionOutput::new(w.e.funder_value - amount as u64 - SHARE_UTXO_VALUE, anyone()),
    ];
    (build(inputs, entries, outputs), next)
}

#[tokio::test]
async fn deposits_mint_shares_at_nav_and_keep_a_quarter_in_the_junior_tranche() {
    let mut w = world(POLICY, 0).await;
    let (sv, _) = navs(&w.v.state, w.v.value as i64);
    let amount = 50 * KAS;
    let shares = mul_div(amount, w.v.state.senior_shares, sv);
    let (t, _) = deposit_tx(&w, 0, amount, shares + 1);
    refused(&mut w.e, t, "une part de trop").await;
    let (t, _) = deposit_tx(&w, 0, 200 * KAS, mul_div(200 * KAS, w.v.state.senior_shares, sv));
    refused(&mut w.e, t, "dépôt senior qui ferait passer la junior sous 25 %").await;
    let (_, jv) = navs(&w.v.state, w.v.value as i64);
    let (t, _) = deposit_tx(&w, 1, 10 * KAS, mul_div(10 * KAS, w.v.state.junior_shares, jv));
    w.e.mempool(&t).expect("dépôt junior");
    let (t, _) = deposit_tx(&w, 0, amount, shares);
    w.e.mempool(&t).expect("dépôt senior honnête");
    let st = w.e.mine(vec![t]).await.unwrap();
    assert!(matches!(st, BlockStatus::StatusUTXOValid));
}

fn withdraw_tx(w: &World, holder: &Tok, payout: i64, next: VaultState, payee: [u8; 32]) -> Transaction {
    let reserve = &w.sen_reserve;
    let (pre, suf) = share_bytes();
    let vault_args = vec![
        ArtifactValue::Int(0),
        ArtifactValue::Int(1),
        ArtifactValue::Int(2),
        ArtifactValue::Int(1),
        ArtifactValue::Int(2),
        ArtifactValue::Bytes(pre),
        ArtifactValue::Bytes(suf),
    ];
    let reserve_next = ShareState { amount: reserve.state.amount + holder.state.amount, ..reserve.state };
    let entries = vec![v_entry(&w.v), tok_entry(holder), tok_entry(reserve)];
    let pay = TransactionOutput::new(
        payout as u64,
        kaspa_txscript::pay_to_address_script(&kaspa_addresses::Address::new(kaspa_addresses::Prefix::Testnet, kaspa_addresses::Version::PubKey, &payee)),
    );
    let outputs = vec![
        v_out(&next, &w.v.policy, w.v.value - payout as u64, 0),
        share_output(&reserve_next, QSEN, 1, 2 * SHARE_UTXO_VALUE - 1_000_000),
        pay,
    ];
    let mut tx = build(
        vec![(w.v.outpoint, vec![], 400), (holder.outpoint, vec![], 300), (reserve.outpoint, vec![], 300)],
        entries.clone(),
        outputs,
    );
    let sig = tx_signature(&tx, &entries, 1, &alice());
    let mut witness = vec![0u8];
    witness.extend(sig);
    tx.inputs[0].signature_script = spk_with_redeem(&vault_real(&w.v.state, &w.v.policy), "withdraw", &vault_args);
    tx.inputs[1].signature_script = spk_with_redeem(&share_at(&holder.state), "transfer", &transfer_args(&[reserve_next], witness));
    tx.inputs[2].signature_script = spk_with_redeem(&share_at(&reserve.state), "transfer_delegator", &[ArtifactValue::Bytes(vec![])]);
    tx.finalize();
    tx
}

#[tokio::test]
async fn a_senior_holder_redeems_at_nav_and_cannot_take_more() {
    let mut w = world(POLICY, 0).await;
    let holder = w.alice_sen.clone();
    let (sv, _) = navs(&w.v.state, w.v.value as i64);
    let shares = holder.state.amount;
    let payout = mul_div(shares, sv, w.v.state.senior_shares);
    let next = VaultState {
        senior_principal: w.v.state.senior_principal - mul_div(w.v.state.senior_principal, shares, w.v.state.senior_shares),
        senior_shares: w.v.state.senior_shares - shares,
        ..w.v.state
    };
    let t = withdraw_tx(&w, &holder, payout + 1, next, holder.state.owner);
    refused(&mut w.e, t, "un sompi de plus au porteur").await;
    let t = withdraw_tx(&w, &holder, payout, next, miner_xonly());
    refused(&mut w.e, t, "paiement à une autre clé que le porteur").await;
    let t = withdraw_tx(&w, &holder, payout, next, holder.state.owner);
    w.e.mempool(&t).expect("rachat honnête");
}

struct Written {
    tx: Transaction,
    terms: Terms,
    collar_cov: Hash,
    next_vault: VaultState,
    put_coll: i64,
}

fn write_tx(w: &World, notional: i64, tweak: impl Fn(&mut Terms), call_coll_bps: i64) -> Written {
    write_tx_full(w, notional, tweak, call_coll_bps, 0)
}

fn write_tx_full(w: &World, notional: i64, tweak: impl Fn(&mut Terms), call_coll_bps: i64, vault_delta: i64) -> Written {
    let acc = w.e.state;
    let revenue = notional * acc.last_h;
    let put_coll = revenue * 6000 / 10000;
    let call_coll = revenue * call_coll_bps / 10000;
    let base = spot_hp(&acc) * 9715 / 10000;
    let mut terms = Terms {
        notional,
        floor_hp: base * w.v.policy.floor_bps / 10000,
        cap_hp: base * w.v.policy.cap_bps / 10000,
        tenor: w.v.policy.tenor,
        window: w.v.policy.window,
        w0_dt: acc.sum_dt,
        w0_p_dt: acc.sum_p_dt,
        w0_hp_dt: acc.sum_hp_dt,
        put_coll,
        called_at: 0,
        called_side: 0,
        proven: 1,
    };
    tweak(&mut terms);
    let collar_value = (put_coll + call_coll) as u64;
    let mut collar_out = TransactionOutput::new(collar_value, script_public_key_of(&collar_at(&terms)));
    let collar_cov = kaspa_consensus_core::hashing::covenant_id::covenant_id(w.e.funder, std::iter::once((3u32, &collar_out)));
    collar_out.covenant = Some(CovenantBinding::new(3, collar_cov));
    let bound = RouterState { collar_cov: collar_cov.as_bytes(), ..w.router.state };
    let next_vault = VaultState { exposure: w.v.state.exposure + put_coll, ..w.v.state };
    let (pre, suf) = template_bytes(&collar_at(&any_terms()));
    let (rpre, rsuf) = template_bytes(&router_at(&any_router()));
    let (gout, gidx, gval) = w.router.genesis;
    let vault_args = vec![
        ArtifactValue::Int(1),
        ArtifactValue::Int(2),
        ArtifactValue::Int(3),
        ArtifactValue::Int(notional),
        ArtifactValue::Bytes(vec![0; 32]),
        ArtifactValue::Bytes(pre),
        ArtifactValue::Bytes(suf),
        ArtifactValue::Bytes(gout.transaction_id.as_bytes().to_vec()),
        ArtifactValue::Int(gout.index as i64),
        ArtifactValue::Int(gidx as i64),
        ArtifactValue::Int(gval as i64),
        ArtifactValue::Bytes(rpre),
        ArtifactValue::Bytes(rsuf),
    ];
    let entries = vec![
        v_entry(&w.v),
        acc_entry(&acc, w.e.value),
        router_utxo_entry(&w.router),
        UtxoEntry::new(w.e.funder_value, anyone(), 0, false, None),
    ];
    let outputs = vec![
        v_out(&next_vault, &w.v.policy, (w.v.value as i64 - put_coll + vault_delta) as u64, 0),
        acc_continuation(&acc, w.e.value, 1),
        router_output(&bound, w.router.value, 2, w.router.cov),
        collar_out,
        TransactionOutput::new(w.e.funder_value - call_coll as u64, anyone()),
    ];
    let mut tx = build(
        vec![(w.v.outpoint, vec![], 500), (w.e.outpoint, observe_sigscript(&acc), 50), (w.router.outpoint, vec![], 50), (w.e.funder, vec![], 1)],
        entries.clone(),
        outputs,
    );
    let sig = tx_signature(&tx, &entries, 2, &miner_key());
    tx.inputs[0].signature_script = spk_with_redeem(&vault_real(&w.v.state, &w.v.policy), "write", &vault_args);
    tx.inputs[2].signature_script = spk_with_redeem(&router_at(&w.router.state), "bind", &[ArtifactValue::Bytes(collar_cov.as_bytes().to_vec()), ArtifactValue::Bytes(sig)]);
    tx.finalize();
    Written { tx, terms, collar_cov, next_vault, put_coll }
}

fn notional_for(w: &World, put_coll_kas: i64) -> i64 {
    put_coll_kas * KAS * 10000 / 6000 / w.e.state.last_h
}

#[tokio::test]
async fn the_vault_writes_a_collar_from_the_accumulator_within_its_limits() {
    let mut w = world(POLICY, 4).await;
    assert!(w.e.state.last_h > 0);
    let ok = write_tx(&w, notional_for(&w, 50), |_| {}, 4000);
    let n = ok.terms.notional;
    let t = write_tx(&w, notional_for(&w, 120), |_| {}, 4000).tx;
    refused(&mut w.e, t, "exposition au-delà de 25 %").await;
    let t = write_tx(&w, n, |t| t.floor_hp += 1, 4000).tx;
    refused(&mut w.e, t, "plancher différent de la politique").await;
    let t = write_tx(&w, n, |t| t.w0_hp_dt -= 1, 4000).tx;
    refused(&mut w.e, t, "cumuls d'écriture qui ne sont pas ceux de l'accumulateur").await;
    let t = write_tx(&w, n, |_| {}, 3999).tx;
    refused(&mut w.e, t, "collatéral du call sous 0,4 × H").await;
    w.e.mempool(&ok.tx).expect("écriture honnête");
    let st = w.e.mine(vec![ok.tx.clone()]).await.unwrap();
    assert!(matches!(st, BlockStatus::StatusUTXOValid));
}

#[tokio::test]
async fn the_collar_size_is_capped_by_proven_production() {
    let mut w = world(POLICY, 1).await;
    let production = w.router.state.cur + w.router.state.prev;
    let revenue_cap = production * 214 / 100 * 9000 / 10000;
    let n_ok = revenue_cap / w.e.state.last_h;
    let t = write_tx(&w, n_ok + 2, |_| {}, 4000).tx;
    refused(&mut w.e, t, "taille au-delà de 0,9 × la production prouvée").await;
    let t = write_tx(&w, n_ok, |_| {}, 4000).tx;
    w.e.mempool(&t).expect("taille dans la limite");
}

#[tokio::test]
async fn new_writes_pause_when_the_hashrate_jumps() {
    let paused = VaultPolicy { pause_pct: -50, ..POLICY };
    let mut w = world(paused, 4).await;
    assert!(w.e.state.rate_prev > 0, "{:?}", w.e.state);
    let t = write_tx(&w, notional_for(&w, 10), |_| {}, 4000).tx;
    refused(&mut w.e, t, "écriture pendant la pause").await;
}

#[tokio::test]
async fn settlement_returns_the_collateral_and_releases_the_exposure() {
    let mut w = world(POLICY, 4).await;
    let wr = write_tx(&w, notional_for(&w, 50), |_| {}, 4000);
    w.e.mempool(&wr.tx).expect("écriture");
    w.e.mine(vec![wr.tx.clone()]).await.unwrap();
    w.e.outpoint = TransactionOutpoint::new(wr.tx.id(), 1);
    w.e.funder = TransactionOutpoint::new(wr.tx.id(), 4);
    w.e.funder_value = wr.tx.outputs[4].value;
    w.v = V { outpoint: TransactionOutpoint::new(wr.tx.id(), 0), state: wr.next_vault, policy: w.v.policy, value: wr.tx.outputs[0].value };
    let c = CollarUtxo { cov: wr.collar_cov, outpoint: TransactionOutpoint::new(wr.tx.id(), 3), terms: wr.terms, value: wr.tx.outputs[3].value };
    for b in [20, 26] {
        let wit = w.e.witness(b);
        w.e.accept(&wit).await;
    }
    let (hp, p, _) = avg(&w.e.state, &c.terms);
    let (put, call) = raw_legs(&c.terms, hp, p);
    let (to_miner, to_vault) = split(&c.terms, c.value as i64, put, call);
    let released = VaultState { exposure: w.v.state.exposure - wr.put_coll, ..w.v.state };
    let build_settle = |vault_next: VaultState| {
        let mut outputs = vec![acc_continuation(&w.e.state, w.e.value, 0), v_out(&vault_next, &w.v.policy, w.v.value + to_vault as u64, 2)];
        if to_miner > 0 {
            outputs.push(miner_output(to_miner as u64));
        }
        build(
            vec![
                (w.e.outpoint, observe_sigscript(&w.e.state), 50),
                (c.outpoint, spk_with_redeem(&collar_at(&c.terms), "settle", &[ArtifactValue::Int(0), ArtifactValue::Int(2), ArtifactValue::Int(2)]), 200),
                (w.v.outpoint, spk_with_redeem(&vault_real(&w.v.state, &w.v.policy), "receive", &[ArtifactValue::Int(1)]), 300),
            ],
            vec![acc_entry(&w.e.state, w.e.value), collar_entry(&c), v_entry(&w.v)],
            outputs,
        )
    };
    let bad = build_settle(w.v.state);
    let good = build_settle(VaultState { exposure: 0, ..released });
    refused(&mut w.e, bad, "règlement sans libérer l'exposition").await;
    w.e.mempool(&good).expect("règlement honnête, exposition libérée");
}

#[tokio::test]
async fn a_router_created_with_forged_production_is_refused() {
    let mut w = world(POLICY, 4).await;
    let honest = write_tx(&w, notional_for(&w, 10), |_| {}, 4000).tx;
    let r = w.e.mempool(&honest);
    assert!(r.is_ok(), "routeur né à zéro et nourri de vraies coinbases : {r:?} {:?}", w.router.state);
    let forged_state = RouterState { cur: 1_000_000 * KAS, ..w.router.state };
    let forged = create_router_with_state(&mut w.e, forged_state).await;
    w.router = forged;
    let t = write_tx(&w, notional_for(&w, 10), |_| {}, 4000).tx;
    refused(&mut w.e, t, "routeur créé avec une production inventée").await;
}

#[tokio::test]
async fn the_junior_tranche_absorbs_losses_first() {
    let mut w = world_with(POLICY, 0, 400 * KAS as u64).await;
    let (sv, jv) = navs(&w.v.state, w.v.value as i64);
    assert_eq!((sv, jv), (300 * KAS, 100 * KAS), "perte de 50 KAS portée par la junior");
    let holder = w.alice_sen.clone();
    let shares = holder.state.amount;
    let payout = mul_div(shares, sv, w.v.state.senior_shares);
    assert_eq!(payout, 50 * KAS, "le senior est remboursé au pair");
    let next = VaultState {
        senior_principal: w.v.state.senior_principal - mul_div(w.v.state.senior_principal, shares, w.v.state.senior_shares),
        senior_shares: w.v.state.senior_shares - shares,
        ..w.v.state
    };
    let t = withdraw_tx(&w, &holder, payout, next, holder.state.owner);
    w.e.mempool(&t).expect("rachat senior au pair malgré la perte");
}

fn unproven_write_tx(w: &World, notional: i64, claim_proven: bool) -> Transaction {
    let acc = w.e.state;
    let revenue = notional * acc.last_h;
    let put_coll = revenue * 6000 / 10000;
    let call_coll = revenue * 4000 / 10000;
    let base = spot_hp(&acc) * 9715 / 10000;
    let mut terms = Terms::written_at(&acc, notional, base * w.v.policy.floor_bps / 10000, base * w.v.policy.cap_bps / 10000, w.v.policy.tenor, put_coll);
    terms.window = w.v.policy.window;
    terms.proven = if claim_proven { 1 } else { 0 };
    let mut collar_out = TransactionOutput::new((put_coll + call_coll) as u64, script_public_key_of(&collar_at(&terms)));
    let cov = kaspa_consensus_core::hashing::covenant_id::covenant_id(w.e.funder, std::iter::once((2u32, &collar_out)));
    collar_out.covenant = Some(CovenantBinding::new(2, cov));
    let next = VaultState { exposure: w.v.state.exposure + put_coll, unproven_open: w.v.state.unproven_open + notional, ..w.v.state };
    let (pre, suf) = template_bytes(&collar_at(&any_terms()));
    let args = vec![
        ArtifactValue::Int(1),
        ArtifactValue::Int(-1),
        ArtifactValue::Int(2),
        ArtifactValue::Int(notional),
        ArtifactValue::Bytes(miner_xonly().to_vec()),
        ArtifactValue::Bytes(pre),
        ArtifactValue::Bytes(suf),
        ArtifactValue::Bytes(vec![0; 32]),
        ArtifactValue::Int(0),
        ArtifactValue::Int(0),
        ArtifactValue::Int(0),
        ArtifactValue::Bytes(vec![]),
        ArtifactValue::Bytes(vec![]),
    ];
    build(
        vec![
            (w.v.outpoint, spk_with_redeem(&vault_real(&w.v.state, &w.v.policy), "write", &args), 500),
            (w.e.outpoint, observe_sigscript(&acc), 50),
            (w.e.funder, vec![], 1),
        ],
        vec![v_entry(&w.v), acc_entry(&acc, w.e.value), UtxoEntry::new(w.e.funder_value, anyone(), 0, false, None)],
        vec![
            v_out(&next, &w.v.policy, w.v.value - put_coll as u64, 0),
            acc_continuation(&acc, w.e.value, 1),
            collar_out,
            TransactionOutput::new(w.e.funder_value - call_coll as u64, anyone()),
        ],
    )
}

#[tokio::test]
async fn miners_without_proof_share_a_capped_budget() {
    let mut w = world(POLICY, 0).await;
    let cap = w.v.policy.unproven_cap;
    let t = unproven_write_tx(&w, cap + 1, false);
    refused(&mut w.e, t, "au-delà du plafond des mineurs sans preuve").await;
    let t = unproven_write_tx(&w, cap / 2, true);
    refused(&mut w.e, t, "collar marqué prouvé sans routeur").await;
    let t = unproven_write_tx(&w, cap / 2, false);
    w.e.mempool(&t).expect("écriture sans preuve dans le plafond");
}

fn init_tx(v: &V, sen: &Tok, jun: &Tok, signer: Option<&secp256k1::Keypair>, next: VaultState) -> Transaction {
    let entries = vec![v_entry(v), tok_entry(sen), tok_entry(jun)];
    let mut tx = build(
        vec![(v.outpoint, vec![], 300), (sen.outpoint, vec![], 300), (jun.outpoint, vec![], 300)],
        entries.clone(),
        vec![
            v_out(&next, &v.policy, v.value, 0),
            share_output(&sen.state, sen.cov, 1, SHARE_UTXO_VALUE),
            share_output(&jun.state, jun.cov, 2, SHARE_UTXO_VALUE),
        ],
    );
    let sig = signer.map(|k| tx_signature(&tx, &entries, 0, k)).unwrap_or(vec![0; 65]);
    tx.inputs[0].signature_script = spk_with_redeem(&vault_real(&v.state, &v.policy), "init", &[ArtifactValue::Int(1), ArtifactValue::Int(2), ArtifactValue::Bytes(sig)]);
    tx.inputs[1].signature_script = spk_with_redeem(&share_at(&sen.state), "transfer", &transfer_args(&[sen.state], vec![0u8]));
    tx.inputs[2].signature_script = spk_with_redeem(&share_at(&jun.state), "transfer", &transfer_args(&[jun.state], vec![0u8]));
    tx.finalize();
    tx
}

#[tokio::test]
async fn the_vault_learns_its_share_tokens_once_with_the_deployer_signature() {
    let fresh = VaultState { qsen_cov: [0; 32], qjun_cov: [0; 32], ..INITIAL };
    let v = V { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x91; 32]), 0), state: fresh, policy: POLICY, value: 450 * KAS as u64 };
    let sen = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x92; 32]), 0), state: ShareState { amount: 1_000_000 * KAS, owner: VAULT_COV, scheme: 4 }, cov: QSEN };
    let jun = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x93; 32]), 0), state: ShareState { amount: 1_000_000 * KAS, owner: VAULT_COV, scheme: 4 }, cov: QJUN };
    let other = Tok { outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x94; 32]), 0), state: ShareState { amount: 1_000_000 * KAS, owner: [9; 32], scheme: 4 }, cov: [0x55; 32] };
    let extra = vec![(v.outpoint, v_entry(&v)), (sen.outpoint, tok_entry(&sen)), (jun.outpoint, tok_entry(&jun)), (other.outpoint, tok_entry(&other))];
    let mut e = env_extra(4, None, extra).await;
    let next = VaultState { qsen_cov: QSEN, qjun_cov: QJUN, ..fresh };
    let t = init_tx(&v, &sen, &jun, None, next);
    refused(&mut e, t, "initialisation sans la signature du déployeur").await;
    let t = init_tx(&v, &sen, &other, Some(&deployer_key()), VaultState { qjun_cov: [0x55; 32], ..next });
    refused(&mut e, t, "réserve qui n'appartient pas au coffre").await;
    let t = init_tx(&v, &sen, &jun, Some(&deployer_key()), next);
    e.mempool(&t).expect("initialisation signée");
    e.mine(vec![t.clone()]).await.unwrap();
    let v2 = V { outpoint: TransactionOutpoint::new(t.id(), 0), state: next, ..v };
    let sen2 = Tok { outpoint: TransactionOutpoint::new(t.id(), 1), ..sen };
    let jun2 = Tok { outpoint: TransactionOutpoint::new(t.id(), 2), ..jun };
    let t = init_tx(&v2, &sen2, &jun2, Some(&deployer_key()), next);
    refused(&mut e, t, "seconde initialisation").await;
}

#[tokio::test]
async fn red_team_attacks_on_the_vault_are_refused() {
    let attacks = red_team("vault");
    assert!(!attacks.is_empty());
    let w = world(POLICY, 4).await;
    let h = w.e.state.last_h;
    let assets = w.v.value as i64 + w.v.state.exposure;
    let by_exposure = (assets / 4 - w.v.state.exposure) * 10000 / 6000;
    let production = w.router.state.cur + w.router.state.prev;
    let by_production = production * 214 / 100 * 9000 / 10000;
    let n_max = by_exposure.min(by_production) / h;
    let honest = write_tx(&w, n_max, |_| {}, 4000).tx;
    assert!(w.e.mempool(&honest).is_ok(), "l'écriture honnête au maximum passe");
    let n = n_max / 2;
    let mut accepted = Vec::new();
    for a in &attacks {
        let tx = match a.operator.as_str() {
            "write_terms" => write_tx(&w, n, |t| *term_field(t, &a.field) += a.delta, 4000).tx,
            "write_notional" => {
                let attack_n = (n_max * a.delta + 99) / 100;
                if attack_n <= n_max {
                    continue;
                }
                write_tx(&w, attack_n, |_| {}, 4000).tx
            }
            "write_vault_value" => write_tx_full(&w, n, |_| {}, 4000, a.delta).tx,
            "write_call_bps" => write_tx(&w, n, |_| {}, a.delta).tx,
            other => panic!("opérateur inconnu {other}"),
        };
        if w.e.mempool(&tx).is_ok() {
            accepted.push(format!("{} ({})", a.id, a.invariant));
        }
    }
    assert!(accepted.is_empty(), "attaques acceptées : {accepted:?}");
}
