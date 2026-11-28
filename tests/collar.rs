use kaspa_consensus_core::blockstatus::BlockStatus;
use kaspa_consensus_core::tx::{Transaction, TransactionId, TransactionOutpoint};
use quorum_tests::*;
use silverscript_abi::ArtifactValue;

const NOTIONAL: i64 = 1000;
const PUT_COLL: u64 = 300_000_000;
const CALL_COLL: u64 = 200_000_000;

fn vault_genesis() -> (TransactionOutpoint, kaspa_consensus_core::tx::UtxoEntry, VaultUtxo) {
    let outpoint = TransactionOutpoint::new(TransactionId::from_bytes([4; 32]), 0);
    let v = VaultUtxo { outpoint, value: 10_000_000_000 };
    (outpoint, vault_entry(&v), v)
}

async fn setup() -> (Env, VaultUtxo) {
    let (o, entry, v) = vault_genesis();
    let mut e = env_extra(60, None, vec![(o, entry)]).await;
    let w = e.witness(3);
    e.accept(&w).await;
    let w = e.witness(5);
    e.accept(&w).await;
    (e, v)
}

async fn mine_ok(e: &mut Env, tx: &Transaction) {
    e.mempool(tx).expect("mempool");
    let st = e.mine(vec![tx.clone()]).await.expect("bloc");
    assert!(matches!(st, BlockStatus::StatusUTXOValid), "{st:?}");
    e.outpoint = TransactionOutpoint::new(tx.id(), 0);
}

fn expected_settlement(e: &Env, c: &CollarUtxo) -> (i64, i64) {
    let (hp, p, _) = avg(&e.state, &c.terms);
    let (put, call) = raw_legs(&c.terms, hp, p);
    split(&c.terms, c.value as i64, put, call)
}

async fn written(e: &mut Env, floor_x: i64, cap_x: i64, tenor: i64) -> CollarUtxo {
    let hp = spot_hp(&e.state);
    assert!(hp > 0, "{:?}", e.state);
    let terms = Terms::written_at(&e.state, NOTIONAL, hp * floor_x / 100, hp * cap_x / 100, tenor, PUT_COLL as i64);
    write_collar(e, terms, PUT_COLL + CALL_COLL).await
}

async fn advance(e: &mut Env, blocks: &[u64]) {
    for b in blocks {
        let w = e.witness(*b);
        e.accept(&w).await;
    }
}

#[tokio::test]
async fn the_put_pays_the_miner_on_the_contract_average_without_any_signature() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 200, 1000, 5).await;
    advance(&mut e, &[9, 14]).await;
    let (to_miner, to_vault) = expected_settlement(&e, &c);
    assert!(to_miner > CALL_COLL as i64, "le put paie : {to_miner}");
    let tx = settle_tx(&e, &c, &v, "settle", to_miner, to_vault);
    mine_ok(&mut e, &tx).await;
}

#[tokio::test]
async fn the_call_pays_the_vault_above_the_cap() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 1, 10, 5).await;
    advance(&mut e, &[9, 14]).await;
    let (to_miner, to_vault) = expected_settlement(&e, &c);
    assert!(to_vault > PUT_COLL as i64 && to_miner < CALL_COLL as i64, "le call paie : {to_miner} {to_vault}");
    let tx = settle_tx(&e, &c, &v, "settle", to_miner, to_vault);
    mine_ok(&mut e, &tx).await;
}

#[tokio::test]
async fn inside_the_collar_each_side_gets_its_collateral_back() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 1, 1000, 5).await;
    advance(&mut e, &[9, 14]).await;
    let (to_miner, to_vault) = expected_settlement(&e, &c);
    assert_eq!((to_miner, to_vault), (CALL_COLL as i64, PUT_COLL as i64));
    let tx = settle_tx(&e, &c, &v, "settle", to_miner, to_vault);
    mine_ok(&mut e, &tx).await;
}

#[tokio::test]
async fn settlement_attacks_are_refused() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 200, 1000, 5).await;
    advance(&mut e, &[7]).await;
    let (m, vv) = expected_settlement(&e, &c);
    let t = settle_tx(&e, &c, &v, "settle", m, vv);
    refused(&mut e, t, "règlement avant l'échéance").await;

    advance(&mut e, &[14]).await;
    let (m, vv) = expected_settlement(&e, &c);
    let t = settle_tx(&e, &c, &v, "settle", m + 1, vv - 1);
    refused(&mut e, t, "un sompi de plus au mineur").await;
    let t = settle_tx(&e, &c, &v, "settle", m - 1, vv + 1);
    refused(&mut e, t, "un sompi de plus au coffre").await;
    let t = settle_tx(&e, &c, &v, "settle", m, vv - 1);
    refused(&mut e, t, "un sompi gardé par le keeper").await;

    let base = settle_tx(&e, &c, &v, "settle", m, vv);
    let mut inputs: Vec<_> = base.inputs.iter().map(|i| (i.previous_outpoint, i.signature_script.clone(), i.compute_commit.compute_budget().unwrap())).collect();
    inputs.push((e.funder, vec![], 1));
    let mut outputs = base.outputs.clone();
    outputs.push(collar_continuation(&c.terms, 1_000_000_000, 1, c.cov));
    outputs.push(kaspa_consensus_core::tx::TransactionOutput::new(e.funder_value - 1_000_000_000, anyone()));
    let entries = vec![acc_entry(&e.state, e.value), collar_entry(&c), vault_entry(&v), kaspa_consensus_core::tx::UtxoEntry::new(e.funder_value, anyone(), 0, false, None)];
    let t = build(inputs, entries, outputs);
    refused(&mut e, t, "le collar se recrée au règlement").await;

    let honest = settle_tx(&e, &c, &v, "settle", m, vv);
    assert!(e.mempool(&honest).is_ok(), "le règlement honnête passe après les attaques");
}

#[tokio::test]
async fn a_foreign_accumulator_is_refused() {
    let fake_outpoint = TransactionOutpoint::new(TransactionId::from_bytes([3; 32]), 0);
    let fake_entry = kaspa_consensus_core::tx::UtxoEntry::new(
        1_000_000_000,
        script_public_key_of(&acc_at(&START)),
        0,
        false,
        Some(kaspa_hashes::Hash::from_bytes([3; 32])),
    );
    let (o, entry, v) = vault_genesis();
    let mut e = env_extra(60, None, vec![(o, entry), (fake_outpoint, fake_entry)]).await;
    advance(&mut e, &[3, 5]).await;
    let c = written(&mut e, 200, 1000, 5).await;
    advance(&mut e, &[9, 14]).await;
    let (m, vv) = expected_settlement(&e, &c);
    let mut t = settle_tx(&e, &c, &v, "settle", m, vv);
    t.inputs[0].previous_outpoint = fake_outpoint;
    t.outputs[0].covenant = Some(kaspa_consensus_core::tx::CovenantBinding::new(0, kaspa_hashes::Hash::from_bytes([3; 32])));
    t.finalize();
    refused(&mut e, t, "un accumulateur d'un autre covenant").await;
}

#[tokio::test]
async fn margin_call_window_liquidation_and_cure() {
    let (mut e, v) = setup().await;
    let hp = spot_hp(&e.state);
    let terms = Terms::written_at(&e.state, NOTIONAL * 10, hp * 3, hp * 10, 30, 1_000);
    let c = write_collar(&mut e, terms, 1_000 + CALL_COLL).await;
    advance(&mut e, &[7]).await;

    let not_short = collar_keep_tx(&e, &c, "marginCall", vec![ArtifactValue::Int(0), ArtifactValue::Int(2)], &Terms { called_at: 1, called_side: 2, ..c.terms }, 0);
    refused(&mut e, not_short, "appel sur le call alors qu'il est couvert").await;

    let (_, _, elapsed) = avg(&e.state, &c.terms);
    let called = Terms { called_at: elapsed, called_side: 1, ..c.terms };
    let tx = collar_keep_tx(&e, &c, "marginCall", vec![ArtifactValue::Int(0), ArtifactValue::Int(1)], &called, 0);
    mine_ok(&mut e, &tx).await;
    let c = CollarUtxo { cov: c.cov, outpoint: TransactionOutpoint::new(tx.id(), 1), terms: called, value: c.value };

    let (hp_est, p_est) = estimate(&c.terms, &e.state);
    let (put, call) = raw_legs(&c.terms, hp_est, p_est);
    let (m, vv) = split(&c.terms, c.value as i64, put, call);
    let early = settle_tx(&e, &c, &v, "liquidate", m, vv);
    refused(&mut e, early, "liquidation avant la fin de la fenêtre").await;

    let short_clear = collar_keep_tx(&e, &c, "clear", vec![ArtifactValue::Int(0)], &Terms { called_at: 0, called_side: 0, ..c.terms }, 0);
    refused(&mut e, short_clear, "levée de l'appel sans recharge").await;

    advance(&mut e, &[12]).await;
    let (_, _, now) = avg(&e.state, &c.terms);
    assert!(now >= c.terms.called_at + c.terms.window, "la fenêtre est passée : {now}");
    let (hp_est, p_est) = estimate(&c.terms, &e.state);
    let (put, call) = raw_legs(&c.terms, hp_est, p_est);
    let (m, vv) = split(&c.terms, c.value as i64, put, call);
    let liquidation = settle_tx(&e, &c, &v, "liquidate", m, vv);
    assert!(e.mempool(&liquidation).is_ok(), "liquidation après la fenêtre sans recharge");

    let add = (put.max(1) as u64) * 3;
    let topped = Terms { put_coll: c.terms.put_coll + add as i64, ..c.terms };
    let tx = collar_keep_tx(&e, &c, "topUpPut", vec![ArtifactValue::Int(add as i64)], &topped, add);
    mine_ok(&mut e, &tx).await;
    let c = CollarUtxo { cov: c.cov, outpoint: TransactionOutpoint::new(tx.id(), 1), terms: topped, value: c.value + add };
    let (hp_est, p_est) = estimate(&c.terms, &e.state);
    let (put, call) = raw_legs(&c.terms, hp_est, p_est);
    let (m, vv) = split(&c.terms, c.value as i64, put, call);
    let after = settle_tx(&e, &c, &v, "liquidate", m, vv);
    refused(&mut e, after, "liquidation après recharge").await;
    let cleared = collar_keep_tx(&e, &c, "clear", vec![ArtifactValue::Int(0)], &Terms { called_at: 0, called_side: 0, ..c.terms }, 0);
    mine_ok(&mut e, &cleared).await;
}

#[tokio::test]
async fn each_collar_settles_on_its_own_period() {
    let (mut e, v) = setup().await;
    let a = written(&mut e, 200, 1000, 5).await;
    let w = e.witness(9);
    e.accept_price(&w, PRICE).await;
    let b = written(&mut e, 200, 1000, 5).await;
    for blk in [14, 19] {
        let w = e.witness(blk);
        e.accept_price(&w, PRICE * 115 / 100).await;
    }
    let (_, pa, _) = avg(&e.state, &a.terms);
    let (_, pb, _) = avg(&e.state, &b.terms);
    assert!(pb > pa, "le collar écrit plus tard ne voit que sa période : {pa} {pb}");
    let (ma, va) = expected_settlement(&e, &a);
    let (mb, vb) = expected_settlement(&e, &b);
    assert_ne!((ma, va), (mb, vb));
    let wrong = settle_tx(&e, &b, &v, "settle", ma, va);
    refused(&mut e, wrong, "le collar B réglé sur la période de A").await;
    let ok = settle_tx(&e, &a, &v, "settle", ma, va);
    mine_ok(&mut e, &ok).await;
    let v2 = VaultUtxo { outpoint: TransactionOutpoint::new(ok.id(), 1), value: v.value + va as u64 };
    let ok = settle_tx(&e, &b, &v2, "settle", mb, vb);
    mine_ok(&mut e, &ok).await;
}

#[tokio::test]
async fn day_by_day_sweep_settlement_opens_exactly_at_the_tenor() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 200, 1000, 30).await;
    let mut opened = None;
    for blk in 6..=45u64 {
        let w = e.witness(blk);
        if w.ts as i64 <= e.state.ts {
            continue;
        }
        e.accept(&w).await;
        let (_, _, elapsed) = avg(&e.state, &c.terms);
        let (m, vv) = expected_settlement(&e, &c);
        let tx = settle_tx(&e, &c, &v, "settle", m, vv);
        let ok = e.mempool(&tx).is_ok();
        assert_eq!(ok, elapsed >= 30, "jour {elapsed} : règlement {}", if ok { "accepté" } else { "refusé" });
        if ok && opened.is_none() {
            opened = Some(elapsed);
        }
        if elapsed > 31 {
            break;
        }
    }
    assert_eq!(opened, Some(30));
}

#[tokio::test]
async fn hostile_mutants_of_an_honest_settlement_are_refused() {
    let (mut e, v) = setup().await;
    let c = written(&mut e, 200, 1000, 5).await;
    advance(&mut e, &[9, 14]).await;
    let (m, vv) = expected_settlement(&e, &c);
    let honest = settle_tx(&e, &c, &v, "settle", m, vv);
    assert!(e.mempool(&honest).is_ok());
    let mut accepted = Vec::new();
    let mut total = 0;
    let sig = honest.inputs[1].signature_script.len();
    let redeem = bytecode(&collar_at(&c.terms)).len();
    for pos in 0..sig.saturating_sub(redeem) {
        let mut tx = honest.clone();
        tx.inputs[1].signature_script[pos] ^= 0x01;
        tx.finalize();
        total += 1;
        if e.mempool(&tx).is_ok() {
            accepted.push(format!("sigscript[{pos}]"));
        }
    }
    for (o, _) in honest.outputs.iter().enumerate() {
        for delta in [-1i64, 1] {
            let mut tx = honest.clone();
            tx.outputs[o].value = (tx.outputs[o].value as i64 + delta) as u64;
            tx.finalize();
            total += 1;
            if e.mempool(&tx).is_ok() {
                accepted.push(format!("sortie {o} {delta:+}"));
            }
        }
        let spk = honest.outputs[o].script_public_key.script().to_vec();
        for pos in 0..spk.len() {
            let mut tx = honest.clone();
            let mut s = spk.clone();
            s[pos] ^= 0x01;
            tx.outputs[o].script_public_key = kaspa_consensus_core::tx::ScriptPublicKey::new(0, s.into());
            tx.finalize();
            total += 1;
            if e.mempool(&tx).is_ok() {
                accepted.push(format!("script de la sortie {o}[{pos}]"));
            }
        }
    }
    println!("{total} mutants, acceptés : {accepted:?}");
    assert!(accepted.is_empty(), "{} sur {total} acceptés : {accepted:?}", accepted.len());
}

#[tokio::test]
async fn red_team_attacks_on_the_collar_are_refused() {
    let attacks = red_team("collar");
    assert!(!attacks.is_empty());
    let (mut e, v) = setup().await;
    let c = written(&mut e, 200, 1000, 5).await;
    advance(&mut e, &[7]).await;
    let mut accepted = Vec::new();
    let mut check = |e: &Env, tx: Transaction, a: &Attack, acc: &mut Vec<String>| {
        if e.mempool(&tx).is_ok() {
            acc.push(format!("{} ({})", a.id, a.invariant));
        }
    };
    for a in attacks.iter().filter(|a| a.operator != "payout_shift") {
        let tx = match a.operator.as_str() {
            "settle_early" => {
                let (m, vv) = expected_settlement(&e, &c);
                settle_tx(&e, &c, &v, "settle", m, vv)
            }
            "continuation_terms" => {
                let mut next = c.terms;
                *term_field(&mut next, &a.field) += a.delta;
                collar_keep_tx(&e, &c, "topUpCall", vec![ArtifactValue::Int(100_000_000)], &next, 100_000_000)
            }
            "liquidate_uncalled" => {
                let (hp, p) = estimate(&c.terms, &e.state);
                let (put, call) = raw_legs(&c.terms, hp, p);
                let (m, vv) = split(&c.terms, c.value as i64, put, call);
                settle_tx(&e, &c, &v, "liquidate", m, vv)
            }
            "margin_call_covered" => {
                let side = if a.delta == 1 { 1 } else { 2 };
                let (_, _, elapsed) = avg(&e.state, &c.terms);
                collar_keep_tx(&e, &c, "marginCall", vec![ArtifactValue::Int(0), ArtifactValue::Int(side)], &Terms { called_at: elapsed, called_side: side, ..c.terms }, 0)
            }
            other => panic!("opérateur inconnu {other}"),
        };
        check(&e, tx, a, &mut accepted);
    }
    let honest_topup = collar_keep_tx(&e, &c, "topUpCall", vec![ArtifactValue::Int(100_000_000)], &c.terms, 100_000_000);
    assert!(e.mempool(&honest_topup).is_ok(), "la recharge honnête passe");
    advance(&mut e, &[14]).await;
    let (m, vv) = expected_settlement(&e, &c);
    for a in attacks.iter().filter(|a| a.operator == "payout_shift") {
        let tx = settle_tx(&e, &c, &v, "settle", m + a.delta, vv + a.delta2);
        check(&e, tx, a, &mut accepted);
    }
    assert!(e.mempool(&settle_tx(&e, &c, &v, "settle", m, vv)).is_ok(), "le règlement honnête passe");
    assert!(accepted.is_empty(), "attaques acceptées : {accepted:?}");
}
