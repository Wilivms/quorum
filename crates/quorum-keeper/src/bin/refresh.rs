use kaspa_consensus_core::tx::{Transaction, TransactionOutpoint};
use kaspa_hashes::Hash;
use kaspa_rpc_core::api::rpc::RpcApi;
use quorum_keeper::*;
use quorum_tx::{client::Tn10, ledger, witness};
use std::{path::Path, str::FromStr};

#[tokio::main]
async fn main() {
    let behind: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(30);
    let batch = load_batch();
    let saved = store::load();
    let tn = Tn10::connect().await.expect("connexion TN10");
    let x = chain::pick_chain_block(&tn, behind).await.expect("bloc de chaîne");
    let cb = chain::chain_block(&tn, x).await.expect("bloc");
    let w = witness::build(&cb, 0, LO_BYTES as usize);
    let header_commit = tn.rpc.get_block(x, false).await.unwrap().header.accepted_id_merkle_root;
    println!("bloc {x} blue_score {} mergeset {} blocs", cb.blue_score, cb.mergeset.len());
    if w.expected_commit != header_commit {
        eprintln!("la commitment recalculée ({}) diffère de celle du bloc ({header_commit})", w.expected_commit);
        std::process::exit(2);
    }
    let next = expected_next(&saved.state, &w, &batch);
    let covenant = Hash::from_str(&saved.covenant_id).unwrap();
    let outpoint = TransactionOutpoint::new(Hash::from_str(&saved.txid).unwrap(), saved.index);
    let tx: Transaction = refresh_tx(outpoint, &saved.state, &next, &w, &batch, covenant, saved.value, saved.value - FEE);
    let txid = tn.submit_raw(&tx).await.expect("envoi");
    ledger::record(Path::new("out/testnet_txids.json"), &txid, &format!("relevé de l'accumulateur au bloc {x} (blue_score {})", cb.blue_score), saved.value - FEE).unwrap();
    store::save(&store::Saved { txid: txid.clone(), index: 0, value: saved.value - FEE, state: next, ..saved });
    println!("tx {txid}\nétat {next:?}");
}
