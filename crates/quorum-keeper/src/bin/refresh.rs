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
    let vars = quorum_tx::env::load(Path::new(".env"));
    let keeper = quorum_tx::env::secret(&vars, "KEEPER_KEY").unwrap();
    let (pay_outpoint, pay_entry) = tn
        .utxos(&quorum_tx::client::address_of(&keeper))
        .await
        .unwrap()
        .into_iter()
        .max_by_key(|(_, e)| e.amount)
        .expect("KEEPER sans UTXO : le financer d'abord");
    let payer = Payer { secret: keeper, outpoint: pay_outpoint, entry: pay_entry };
    let tx: Transaction = refresh_tx(outpoint, &saved.state, &next, &w, &batch, covenant, saved.value, &payer);
    if std::env::var("DRYRUN").is_ok() {
        dry_run(&tx, &saved, &batch, x, header_commit, payer.entry.clone());
        return;
    }
    let txid = tn.submit_raw(&tx).await.expect("envoi");
    ledger::record(Path::new("out/testnet_txids.json"), &txid, &format!("relevé de l'accumulateur au bloc {x} (blue_score {}), frais payés par KEEPER", cb.blue_score), saved.value).unwrap();
    store::save(&store::Saved { txid: txid.clone(), index: 0, value: saved.value, state: next, ..saved });
    println!("tx {txid}\nétat {next:?}");
}

struct Accessor(Hash, Hash);

impl kaspa_txscript::SeqCommitAccessor for Accessor {
    fn is_chain_ancestor_from_pov(&self, h: Hash) -> Option<bool> {
        Some(h == self.0)
    }
    fn seq_commitment_within_depth(&self, h: Hash) -> Option<Hash> {
        (h == self.0).then_some(self.1)
    }
}

fn dry_run(tx: &Transaction, saved: &store::Saved, batch: &PriceBatch, x: Hash, commit: Hash, payer_entry: kaspa_consensus_core::tx::UtxoEntry) {
    use kaspa_consensus_core::hashing::sighash::SigHashReusedValuesUnsync;
    use kaspa_consensus_core::tx::{PopulatedTransaction, UtxoEntry, VerifiableTransaction};
    use kaspa_txscript::{caches::Cache, covenants::CovenantsContext, EngineCtx, EngineFlags, TxScriptEngine};
    let acc = compile(&saved.state, pubkeys_value(batch));
    let entry = UtxoEntry::new(saved.value, kaspa_txscript::pay_to_script_hash_script(&bytecode(&acc)), 0, false, Some(Hash::from_str(&saved.covenant_id).unwrap()));
    let populated = PopulatedTransaction::new(tx, vec![entry, payer_entry]);
    let cov = CovenantsContext::from_tx(&populated).expect("contexte covenant");
    let acc_fn = Accessor(x, commit);
    let reused = SigHashReusedValuesUnsync::new();
    let cache = Cache::new(100);
    let mut trace = Vec::new();
    let res = {
        let mut vm = TxScriptEngine::from_transaction_input(
            &populated,
            &tx.inputs[0],
            0,
            populated.utxo(0).unwrap(),
            EngineCtx::new(&cache).with_reused(&reused).with_covenants_ctx(&cov).with_seq_commit_accessor(&acc_fn),
            EngineFlags { sigop_script_units: 0.into() },
        )
        .with_opcode_execution_log_buffer(&mut trace);
        vm.execute()
    };
    let t = String::from_utf8_lossy(&trace);
    let lines: Vec<&str> = t.lines().collect();
    println!("résultat {res:?}\n{}", lines[lines.len().saturating_sub(25)..].join("\n"));
}
