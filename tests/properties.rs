use kaspa_consensus_core::hashing::covenant_id::covenant_id;
use kaspa_consensus_core::tx::{CovenantBinding, Transaction, TransactionId, TransactionOutpoint, TransactionOutput, UtxoEntry};
use kaspa_hashes::Hash;
use proptest::prelude::*;
use quorum_tests::*;
use silverscript_abi::ArtifactValue;

fn op(b: u8) -> TransactionOutpoint {
    TransactionOutpoint::new(TransactionId::from_bytes([b; 32]), 0)
}

fn acc_with(sum_dt: i64, sum_p_dt: i64, sum_hp_dt: i64, last_h: i64, last_price: i64) -> AccState {
    AccState { ts: 1, work: 1, blue_score: 1, sum_dt, sum_p_dt, sum_hp_dt, last_h, last_price, ..START }
}

fn runs(tx: &Transaction, entries: Vec<UtxoEntry>, idx: usize) -> bool {
    trace_input(tx, entries, idx).0 == "Ok(())"
}

fn settle_case(acc: &AccState, terms: &Terms, value: u64, to_miner: i64, to_vault: i64) -> (Transaction, Vec<UtxoEntry>) {
    let cov = Hash::from_bytes([0x44; 32]);
    let c = CollarUtxo { cov, outpoint: op(2), terms: *terms, value };
    let v = VaultUtxo { outpoint: op(3), value: 1_000 * 100_000_000 };
    let mut outputs = vec![acc_continuation(acc, 1_000_000_000, 0), vault_continuation((v.value as i64 + to_vault) as u64, 2)];
    if to_miner > 0 {
        outputs.push(miner_output(to_miner as u64));
    }
    let entries = vec![acc_entry(acc, 1_000_000_000), collar_entry(&c), vault_entry(&v)];
    let tx = build(
        vec![
            (op(1), observe_sigscript(acc), 50),
            (c.outpoint, spk_with_redeem(&collar_at(terms), "settle", &[ArtifactValue::Int(0), ArtifactValue::Int(2), ArtifactValue::Int(2)]), 200),
            (v.outpoint, spk_with_redeem(&vault_stub(), "receive", &[]), 10),
        ],
        entries.clone(),
        outputs,
    );
    (tx, entries)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, .. ProptestConfig::default() })]

    #[test]
    fn collar_settlement_matches_the_model_and_conserves_value(
        hp in 1_000i64..400_000_000,
        price in 100_000i64..20_000_000,
        floor_x in 50i64..120,
        cap_x in 100i64..200,
        notional in 1i64..5_000,
        put_coll in 1_000i64..50_000_000_000,
        call_coll in 1_000i64..50_000_000_000,
        elapsed in 30i64..100_000,
        shift in prop_oneof![Just(-1i64), Just(1i64), -1_000_000i64..1_000_000],
    ) {
        let base = 200_000_000i64;
        let terms = Terms { notional, floor_hp: base * floor_x / 100, cap_hp: base * cap_x / 100, tenor: 30, window: 5, w0_dt: 0, w0_p_dt: 0, w0_hp_dt: 0, put_coll, called_at: 0, called_side: 0, proven: 1 };
        let acc = acc_with(elapsed, price * elapsed, hp * elapsed, 1_000_000, price);
        let value = (put_coll + call_coll) as u64;
        let (avg_hp, avg_p, _) = avg(&acc, &terms);
        let (put, call) = raw_legs(&terms, avg_hp, avg_p);
        let (to_miner, to_vault) = split(&terms, value as i64, put, call);
        prop_assert_eq!(to_miner + to_vault, value as i64);
        prop_assert!(to_miner >= 0 && to_vault >= 0);
        let (tx, entries) = settle_case(&acc, &terms, value, to_miner, to_vault);
        prop_assert!(runs(&tx, entries, 1), "règlement exact refusé");
        if shift != 0 && to_miner + shift >= 0 && to_vault - shift >= 0 {
            let (tx, entries) = settle_case(&acc, &terms, value, to_miner + shift, to_vault - shift);
            prop_assert!(!runs(&tx, entries, 1), "règlement décalé de {} sompi accepté", shift);
        }
    }

    #[test]
    fn collar_settlement_is_refused_before_the_tenor(elapsed in 1i64..30, hp in 1_000i64..400_000_000) {
        let terms = Terms { notional: 10, floor_hp: 100_000_000, cap_hp: 300_000_000, tenor: 30, window: 5, w0_dt: 0, w0_p_dt: 0, w0_hp_dt: 0, put_coll: 1_000_000_000, called_at: 0, called_side: 0, proven: 1 };
        let acc = acc_with(elapsed, 2_600_000 * elapsed, hp * elapsed, 1_000_000, 2_600_000);
        let (a_hp, a_p, _) = avg(&acc, &terms);
        let (put, call) = raw_legs(&terms, a_hp, a_p);
        let (m, v) = split(&terms, 2_000_000_000, put, call);
        let (tx, entries) = settle_case(&acc, &terms, 2_000_000_000, m, v);
        prop_assert!(!runs(&tx, entries, 1));
    }
}

struct WriteCase {
    vault: VaultState,
    value: u64,
    notional: i64,
    last_h: i64,
    production: i64,
    call_bps: i64,
}

fn vault_accepts_by_model(c: &WriteCase) -> bool {
    let revenue = c.notional * c.last_h;
    let put = revenue * 6000 / 10000;
    if put > c.value as i64 || revenue * 10000 > c.production * 214 / 100 * 9000 || c.call_bps < 4000 {
        return false;
    }
    let ex = c.vault.exposure + put;
    let assets = c.value as i64 - put + ex;
    if ex * 10000 > assets * 2500 {
        return false;
    }
    let (_, jv) = navs(&c.vault, assets);
    jv * 10000 >= assets * 2500
}

fn write_case(c: &WriteCase) -> (Transaction, Vec<UtxoEntry>) {
    let policy = VaultPolicy { pause_pct: 1000, ..POLICY };
    let acc = acc_with(100, 2_600_000 * 100, 0, c.last_h, 2_600_000);
    let revenue = c.notional * c.last_h;
    let put_coll = revenue * 6000 / 10000;
    let call_coll = revenue * c.call_bps / 10000;
    let base = spot_hp(&acc) * 9715 / 10000;
    let router_zero = RouterState { miner: miner_xonly(), bucket_start: 0, cur: 0, prev: 0, collar_cov: [0; 32] };
    let genesis_value = 1_000_000_000u64;
    let genesis_out = TransactionOutput::new(genesis_value, script_public_key_of(&router_at(&router_zero)));
    let router_cov = covenant_id(op(9), std::iter::once((0u32, &genesis_out)));
    let router_now = RouterState { cur: c.production, ..router_zero };
    let terms = Terms { notional: c.notional, floor_hp: base * policy.floor_bps / 10000, cap_hp: base * policy.cap_bps / 10000, tenor: policy.tenor, window: policy.window, w0_dt: acc.sum_dt, w0_p_dt: acc.sum_p_dt, w0_hp_dt: acc.sum_hp_dt, put_coll, called_at: 0, called_side: 0, proven: 1 };
    let next = VaultState { exposure: c.vault.exposure + put_coll, ..c.vault };
    let vault_cov = Hash::from_bytes(VAULT_COV);
    let (pre, suf) = template_bytes(&collar_at(&any_terms()));
    let (rpre, rsuf) = template_bytes(&router_at(&any_router()));
    let args = vec![
        ArtifactValue::Int(1), ArtifactValue::Int(2), ArtifactValue::Int(3), ArtifactValue::Int(c.notional),
        ArtifactValue::Bytes(vec![0; 32]), ArtifactValue::Bytes(pre), ArtifactValue::Bytes(suf),
        ArtifactValue::Bytes(op(9).transaction_id.as_bytes().to_vec()), ArtifactValue::Int(0), ArtifactValue::Int(0), ArtifactValue::Int(genesis_value as i64),
        ArtifactValue::Bytes(rpre), ArtifactValue::Bytes(rsuf),
    ];
    let router_entry = UtxoEntry::new(genesis_value, script_public_key_of(&router_at(&router_now)), 0, false, Some(router_cov));
    let entries = vec![
        UtxoEntry::new(c.value, script_public_key_of(&vault_real(&c.vault, &policy)), 0, false, Some(vault_cov)),
        acc_entry(&acc, 1_000_000_000),
        router_entry,
        UtxoEntry::new(1_000_000 * 100_000_000, anyone(), 0, false, None),
    ];
    let mut collar_out = TransactionOutput::new((put_coll + call_coll).max(1) as u64, script_public_key_of(&collar_at(&terms)));
    let collar_cov = covenant_id(op(7), std::iter::once((3u32, &collar_out)));
    collar_out.covenant = Some(CovenantBinding::new(3, collar_cov));
    let outputs = vec![
        TransactionOutput::with_covenant((c.value as i64 - put_coll).max(1) as u64, script_public_key_of(&vault_real(&next, &policy)), Some(CovenantBinding::new(0, vault_cov))),
        acc_continuation(&acc, 1_000_000_000, 1),
        TransactionOutput::with_covenant(genesis_value, script_public_key_of(&router_at(&router_now)), Some(CovenantBinding::new(2, router_cov))),
        collar_out,
    ];
    let tx = build(
        vec![
            (op(5), spk_with_redeem(&vault_real(&c.vault, &policy), "write", &args), 500),
            (op(1), observe_sigscript(&acc), 50),
            (op(6), spk_with_redeem(&router_at(&router_now), "bind", &[ArtifactValue::Bytes(vec![0; 32]), ArtifactValue::Bytes(vec![0; 65])]), 50),
            (op(7), vec![], 1),
        ],
        entries.clone(),
        outputs,
    );
    (tx, entries)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, .. ProptestConfig::default() })]

    #[test]
    fn the_vault_accepts_a_write_exactly_when_its_rules_allow_it(
        senior in 10i64..1_000,
        junior in 1i64..500,
        loss in 0i64..60,
        exposure in 0i64..60,
        notional in 1i64..6,
        last_h in 100_000_000i64..6_000_000_000,
        production in 0i64..2_000_000_000_000,
        call_bps in prop_oneof![Just(4000i64), Just(3999i64), 4000i64..6000],
    ) {
        let kas = 100_000_000i64;
        let vault = VaultState { senior_principal: senior * kas, junior_principal: junior * kas, senior_shares: senior * kas, junior_shares: junior * kas, exposure: exposure * kas, qsen_cov: QSEN, qjun_cov: QJUN, unproven_open: 0 };
        let value = ((senior + junior - loss - exposure).max(1) * kas) as u64;
        let case = WriteCase { vault, value, notional, last_h, production, call_bps };
        let expected = vault_accepts_by_model(&case);
        let (tx, entries) = write_case(&case);
        let got = runs(&tx, entries, 0);
        prop_assert_eq!(got, expected, "écriture : contrat {} modèle {}", got, expected);
    }
}
