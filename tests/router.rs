use kaspa_consensus_core::tx::{Transaction, TransactionId, TransactionOutpoint, TransactionOutput, UtxoEntry};
use quorum_tests::*;
use silverscript_abi::ArtifactValue;

const ROUTER_COV: [u8; 32] = [0x71; 32];

struct Router {
    outpoint: TransactionOutpoint,
    state: RouterState,
    value: u64,
}

fn router_entry(r: &Router) -> UtxoEntry {
    UtxoEntry::new(r.value, script_public_key_of(&router_at(&r.state)), 0, false, Some(kaspa_hashes::Hash::from_bytes(ROUTER_COV)))
}

fn router_out(s: &RouterState, value: u64, auth: u16) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&router_at(s)), Some(kaspa_consensus_core::tx::CovenantBinding::new(auth, kaspa_hashes::Hash::from_bytes(ROUTER_COV))))
}

fn inbox_spk() -> kaspa_consensus_core::tx::ScriptPublicKey {
    script_public_key_of(&inbox_at(ROUTER_COV))
}

async fn setup() -> (Env, Router, Vec<(TransactionOutpoint, UtxoEntry)>) {
    let r = Router {
        outpoint: TransactionOutpoint::new(TransactionId::from_bytes([0x72; 32]), 0),
        state: RouterState { miner: miner_xonly(), bucket_start: 0, cur: 0, prev: 0, collar_cov: [0; 32] },
        value: 1_000_000_000,
    };
    let mut e = env_extra(3, None, vec![(r.outpoint, router_entry(&r))]).await;
    let spk = inbox_spk();
    let mut blocks = Vec::new();
    for _ in 0..4 {
        blocks.push(e.mine_paying(&spk).await);
    }
    for _ in 0..2 {
        blocks.push(e.mine_paying(&anyone()).await);
    }
    let cbs = e.coinbase_outputs_to(&spk, &blocks);
    assert!(cbs.len() >= 2, "des coinbases payent la boîte de réception : {}", cbs.len());
    (e, r, cbs)
}

fn collect_tx(r: &Router, next: &RouterState, cbs: &[(TransactionOutpoint, UtxoEntry)], miner_value: u64, extra: Option<(TransactionOutpoint, Vec<u8>, UtxoEntry, TransactionOutput)>) -> Transaction {
    let n = cbs.len() as i64;
    let collar_idx = if extra.is_some() { 1 + n } else { 0 };
    let args = vec![ArtifactValue::Int(1), ArtifactValue::Int(n), ArtifactValue::Int(collar_idx), ArtifactValue::Int(1)];
    let mut inputs = vec![(r.outpoint, spk_with_redeem(&router_at(&r.state), "collect", &args), 100u16)];
    let mut entries = vec![router_entry(r)];
    for (o, en) in cbs {
        inputs.push((*o, spk_with_redeem(&inbox_at(ROUTER_COV), "sweep", &[]), 10));
        entries.push(en.clone());
    }
    let mut outputs = vec![router_out(next, r.value, 0), miner_output(miner_value)];
    if let Some((o, sig, en, out)) = extra {
        inputs.push((o, sig, 200));
        entries.push(en);
        outputs.push(out);
    }
    build(inputs, entries, outputs)
}

#[tokio::test]
async fn coinbases_are_counted_as_proven_production_and_paid_to_the_miner() {
    let (mut e, r, cbs) = setup().await;
    let sum: i64 = cbs.iter().map(|(_, en)| en.amount as i64).sum();
    let daa = cbs.iter().map(|(_, en)| en.block_daa_score as i64).max().unwrap();
    let next = router_collect_next(&r.state, sum, daa);
    let tx = collect_tx(&r, &next, &cbs, sum as u64 - 100_000, None);
    e.mempool(&tx).expect("collecte honnête");
    let st = e.mine(vec![tx]).await.unwrap();
    assert!(matches!(st, kaspa_consensus_core::blockstatus::BlockStatus::StatusUTXOValid));
    assert!(next.cur + next.prev == sum, "production prouvée = coinbases collectées : {next:?}");
}

#[tokio::test]
async fn router_attacks_are_refused() {
    let (mut e, r, cbs) = setup().await;
    let sum: i64 = cbs.iter().map(|(_, en)| en.amount as i64).sum();
    let daa = cbs.iter().map(|(_, en)| en.block_daa_score as i64).max().unwrap();
    let next = router_collect_next(&r.state, sum, daa);

    let inflated = RouterState { cur: next.cur + 1, ..next };
    let t = collect_tx(&r, &inflated, &cbs, sum as u64 - 100_000, None);
    refused(&mut e, t, "production gonflée").await;

    let t = collect_tx(&r, &next, &cbs, (sum - ROUTER_MAX_FEE - 1) as u64, None);
    refused(&mut e, t, "mineur payé moins que ses coinbases moins les frais").await;

    let funder_as_cb = (e.funder, UtxoEntry::new(e.funder_value, anyone(), 0, false, None));
    let fake = router_collect_next(&r.state, e.funder_value as i64, 0);
    let t = collect_tx(&r, &fake, &[funder_as_cb], e.funder_value - 100_000, None);
    refused(&mut e, t, "une sortie ordinaire comptée comme coinbase").await;

    let mut t = collect_tx(&r, &next, &cbs, sum as u64 - 100_000, None);
    t.inputs.remove(0);
    t.outputs.remove(0);
    t.finalize();
    assert!(e.mempool(&t).is_err(), "la boîte de réception vidée sans le routeur");

    let honest = collect_tx(&r, &next, &cbs, sum as u64 - 100_000, None);
    assert!(e.mempool(&honest).is_ok());
}

#[tokio::test]
async fn a_bound_collar_receives_twenty_percent_of_the_coinbases() {
    let (mut e, mut r, cbs) = setup().await;
    let hp = 1000;
    let terms = Terms::written_at(&START, 1000, hp * 8 / 10, hp * 12 / 10, 30, 300_000_000);
    let c = write_collar(&mut e, terms, 500_000_000).await;

    let bound = RouterState { collar_cov: c.cov.as_bytes(), ..r.state };
    let no_sig = {
        let fake_sig = vec![0u8; 65];
        let inputs = vec![(r.outpoint, spk_with_redeem(&router_at(&r.state), "bind", &[ArtifactValue::Bytes(c.cov.as_bytes().to_vec()), ArtifactValue::Bytes(fake_sig)]), 50u16)];
        build(inputs, vec![router_entry(&r)], vec![router_out(&bound, r.value, 0)])
    };
    refused(&mut e, no_sig, "lien vers un collar sans la signature du mineur").await;

    let mut tx = build(vec![(r.outpoint, vec![], 50)], vec![router_entry(&r)], vec![router_out(&bound, r.value, 0)]);
    let s = tx_signature(&tx, &[router_entry(&r)], 0, &miner_key());
    tx.inputs[0].signature_script = spk_with_redeem(&router_at(&r.state), "bind", &[ArtifactValue::Bytes(c.cov.as_bytes().to_vec()), ArtifactValue::Bytes(s)]);
    tx.finalize();
    e.mempool(&tx).expect("lien signé");
    e.mine(vec![tx.clone()]).await.unwrap();
    r = Router { outpoint: TransactionOutpoint::new(tx.id(), 0), state: bound, value: r.value };

    let sum: i64 = cbs.iter().map(|(_, en)| en.amount as i64).sum();
    let daa = cbs.iter().map(|(_, en)| en.block_daa_score as i64).max().unwrap();
    let next = router_collect_next(&r.state, sum, daa);
    let topup = sum * 20 / 100;
    let collar_in = spk_with_redeem(&collar_at(&c.terms), "topUpCall", &[ArtifactValue::Int(topup)]);
    let extra = Some((c.outpoint, collar_in.clone(), collar_entry(&c), collar_continuation(&c.terms, c.value + topup as u64, (1 + cbs.len()) as u16, c.cov)));
    let tx = collect_tx(&r, &next, &cbs, (sum - topup) as u64 - 100_000, extra);
    e.mempool(&tx).expect("20 % des coinbases au collar");

    let short = Some((c.outpoint, spk_with_redeem(&collar_at(&c.terms), "topUpCall", &[ArtifactValue::Int(topup - 1)]), collar_entry(&c), collar_continuation(&c.terms, c.value + topup as u64 - 1, (1 + cbs.len()) as u16, c.cov)));
    let t = collect_tx(&r, &next, &cbs, (sum - topup) as u64 - 100_000, short);
    refused(&mut e, t, "un sompi de moins au collar").await;
    let t = collect_tx(&r, &next, &cbs, sum as u64 - 100_000, None);
    refused(&mut e, t, "collecte sans verser au collar lié").await;
}
