use kaspa_consensus_core::api::ConsensusApi;
use kaspa_consensus_core::blockstatus::BlockStatus;
use kaspa_consensus_core::tx::{TransactionId, TransactionOutpoint, UtxoEntry};
use quorum_tests::*;
use quorum_tx::witness;
use silverscript_abi::ArtifactValue;

const START: AccState = AccState { ts: 0, work: 0, blue_score: 0, sum_dt: 0, sum_h_dt: 0, last_h: 0, sum_p_dt: 0, sum_hp_dt: 0, last_price: 0 };
const PRICE: i64 = 2_586_000;

#[tokio::test]
async fn chain_shape_and_witness_matches_consensus() {
    let acc = acc_at(&START);
    let outpoint = TransactionOutpoint::new(TransactionId::from_bytes([9; 32]), 0);
    let entry = UtxoEntry::new(1_000_000_000, script_public_key_of(&acc), 0, false, Some(kaspa_hashes::Hash::from_bytes(COV)));
    let initial = vec![(outpoint, entry)];
    let config = config_with(&initial, None);
    let consensus = start(&config, &initial);
    let mut tip = config.genesis.hash;
    for i in 1u64..=6 {
        let h = i.into();
        let st = consensus.add_empty_utxo_valid_block_with_parents(h, vec![tip]).await;
        assert!(matches!(st, Ok(BlockStatus::StatusUTXOValid)), "{st:?}");
        tip = h;
    }
    for i in 2u64..=6 {
        let hdr = consensus.get_header(i.into()).unwrap();
        let cb = chain_block(&consensus, i.into());
        let w = witness::build(&cb, 0, 0);
        println!("bloc {i}: ts_parent={} daa={} bs={} bw={} payload={}", cb.parent_timestamp, cb.daa_score, cb.blue_score, hdr.blue_work, hex(&w.payload));
        assert_eq!(w.expected_commit, hdr.accepted_id_merkle_root, "le témoin recalcule la commitment du consensus");
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Env {
    consensus: kaspa_consensus::consensus::test_consensus::TestConsensus,
    tip: kaspa_hashes::Hash,
    next_id: u64,
    outpoint: TransactionOutpoint,
    state: AccState,
    value: u64,
}

async fn env(blocks: u64) -> Env {
    env_with(blocks, None).await
}

async fn env_with(blocks: u64, finality: Option<u64>) -> Env {
    let acc = acc_at(&START);
    let outpoint = TransactionOutpoint::new(TransactionId::from_bytes([9; 32]), 0);
    let entry = UtxoEntry::new(1_000_000_000, script_public_key_of(&acc), 0, false, Some(kaspa_hashes::Hash::from_bytes(COV)));
    let initial = vec![(outpoint, entry), (funder_outpoint(), funder_entry())];
    let config = config_with(&initial, finality);
    let consensus = start(&config, &initial);
    let mut tip = config.genesis.hash;
    for i in 1..=blocks {
        let h = i.into();
        consensus.add_empty_utxo_valid_block_with_parents(h, vec![tip]).await.unwrap();
        tip = h;
    }
    Env { consensus, tip, next_id: blocks + 1, outpoint, state: START, value: 1_000_000_000 }
}

fn subsidy_of(w: &witness::Witness) -> i64 {
    i64::from_le_bytes(w.payload[8..16].try_into().unwrap())
}

fn work_of(w: &witness::Witness) -> i64 {
    let mut v = 0i64;
    for b in &w.work_hi {
        v = v * 256 + *b as i64;
    }
    v
}

impl Env {
    fn witness(&self, block: u64) -> witness::Witness {
        witness::build(&chain_block(&self.consensus, block.into()), 0, LO_BYTES as usize)
    }

    fn tx_for(&self, w: &witness::Witness, claimed: Option<AccState>, value_out: u64) -> kaspa_consensus_core::tx::Transaction {
        self.tx_with_price(w, claimed, value_out, &PriceBatch::honest(PRICE, w.ts as i64))
    }

    fn tx_with_price(&self, w: &witness::Witness, claimed: Option<AccState>, value_out: u64, p: &PriceBatch) -> kaspa_consensus_core::tx::Transaction {
        let next = claimed.unwrap_or_else(|| expected_next(&self.state, w, subsidy_of(w), work_of(w), p.price));
        refresh_tx(self.outpoint, &self.state, &next, w, p, self.value, value_out)
    }

    fn mempool(&self, tx: &kaspa_consensus_core::tx::Transaction) -> Result<(), String> {
        use kaspa_consensus_core::api::args::TransactionValidationArgs;
        let mut m = kaspa_consensus_core::tx::MutableTransaction::from_tx(tx.clone());
        self.consensus.validate_mempool_transaction(&mut m, &TransactionValidationArgs::default()).map_err(|e| e.to_string())
    }

    async fn mine(&mut self, txs: Vec<kaspa_consensus_core::tx::Transaction>) -> Result<BlockStatus, String> {
        let h = self.next_id.into();
        self.next_id += 1;
        let tip = self.tip;
        let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.consensus.add_utxo_valid_block_with_parents(h, vec![tip], txs)))
            .map_err(|p| p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())?;
        let st = built.await.map_err(|e| e.to_string())?;
        if matches!(st, BlockStatus::StatusUTXOValid) {
            self.tip = h;
        }
        Ok(st)
    }

    async fn accept(&mut self, w: &witness::Witness) {
        let tx = self.tx_for(w, None, self.value);
        self.mempool(&tx).expect("mempool");
        let st = self.mine(vec![tx.clone()]).await.expect("block");
        assert!(matches!(st, BlockStatus::StatusUTXOValid), "{st:?}");
        self.state = expected_next(&self.state, w, subsidy_of(w), work_of(w), PRICE);
        self.outpoint = TransactionOutpoint::new(tx.id(), 0);
    }
}

#[tokio::test]
async fn honest_refreshes_are_accepted_and_the_state_follows_the_chain() {
    let mut e = env(8).await;
    let w1 = e.witness(3);
    e.accept(&w1).await;
    assert_eq!(e.state.sum_dt, 0, "le premier relevé amorce sans durée");
    let w2 = e.witness(7);
    e.accept(&w2).await;
    let dt = (w2.ts - w1.ts) as i64;
    assert!(dt > 0 && e.state.sum_dt == dt && e.state.last_h > 0, "{:?}", e.state);
    assert_eq!(e.state.sum_p_dt, PRICE * dt);
    assert!(e.state.sum_hp_dt > 0, "{:?}", e.state);
}

async fn refused(e: &mut Env, tx: kaspa_consensus_core::tx::Transaction, what: &str) {
    match e.mempool(&tx) {
        Ok(()) => panic!("{what} : accepté par le mempool"),
        Err(m) => assert!(m.contains("signature script") || m.contains("ovenant"), "{what} : refusé par le mempool pour une autre raison : {m}"),
    }
    match e.mine(vec![tx]).await {
        Err(reason) => assert!(reason.contains("SignatureInvalid") || reason.contains("Covenant"), "{what} : refusé pour une raison inattendue : {reason}"),
        Ok(st) => assert!(!matches!(st, BlockStatus::StatusUTXOValid), "{what} : accepté dans un bloc ({st:?})"),
    }
}

async fn primed() -> Env {
    let mut e = env(10).await;
    let w = e.witness(3);
    e.accept(&w).await;
    e
}

#[tokio::test]
async fn attacks_are_refused() {
    let mut e = primed().await;
    let good = e.witness(8);

    let mut w = good.clone();
    w.work_hi = vec![0x7f];
    { let t = e.tx_for(&w, None, e.value); refused(&mut e, t, "faux blue_work").await; }

    let mut w = good.clone();
    w.payload[8] ^= 0x01;
    { let t = e.tx_for(&w, None, e.value); refused(&mut e, t, "subvention falsifiée").await; }

    let mut w = good.clone();
    w.merged_hash = kaspa_hashes::Hash::from_bytes([5; 32]);
    { let t = e.tx_for(&w, None, e.value); refused(&mut e, t, "bloc fusionné inventé").await; }

    let mut w = good.clone();
    w.ts += 1;
    { let t = e.tx_for(&w, None, e.value); refused(&mut e, t, "horodatage falsifié").await; }

    let mut honest = expected_next(&e.state, &good, subsidy_of(&good), work_of(&good), PRICE);
    honest.last_h *= 2;
    { let t = e.tx_for(&good, Some(honest), e.value); refused(&mut e, t, "H gonflé dans l'état suivant").await; }

    let mut honest = expected_next(&e.state, &good, subsidy_of(&good), work_of(&good), PRICE);
    honest.sum_h_dt += 1;
    { let t = e.tx_for(&good, Some(honest), e.value); refused(&mut e, t, "somme H·dt gonflée").await; }

    { let t = e.tx_for(&good, None, e.value - 1); refused(&mut e, t, "un sompi détourné").await; }

    let older = e.witness(2);
    { let t = e.tx_for(&older, None, e.value); refused(&mut e, t, "relevé plus ancien que l'état").await; }

    { let t = e.tx_with_price(&good, None, e.value, &PriceBatch { signer: 1, ..PriceBatch::honest(PRICE, good.ts as i64) }); refused(&mut e, t, "prix signé par une autre clé").await; }

    let bad_price = PriceBatch { price: PRICE * 2, signed_price: PRICE, ..PriceBatch::honest(PRICE, good.ts as i64) };
    { let t = e.tx_with_price(&good, None, e.value, &bad_price); refused(&mut e, t, "prix différent de celui signé").await; }

    let stale_price = PriceBatch { price_ts: good.ts as i64 - 7_200, signed_ts: good.ts as i64 - 7_200, ..PriceBatch::honest(PRICE, good.ts as i64) };
    { let t = e.tx_with_price(&good, None, e.value, &stale_price); refused(&mut e, t, "prix signé trop ancien").await; }

    let jump = PriceBatch::honest(PRICE * 13 / 10, good.ts as i64);
    { let t = e.tx_with_price(&good, None, e.value, &jump); refused(&mut e, t, "saut de prix de 30 % (coupe-circuit)").await; }

    let ok = e.tx_for(&good, None, e.value);
    assert!(e.mempool(&ok).is_ok(), "le relevé honnête passe toujours après les attaques");
}

#[tokio::test]
async fn a_block_older_than_finality_is_refused() {
    let mut e = env_with(14, Some(6)).await;
    println!("finalité {} tip bs {}", e.consensus.params().finality_depth(), e.consensus.get_header(e.tip).unwrap().blue_score);
    let stale = e.witness(3);
    { let t = e.tx_for(&stale, None, e.value); refused(&mut e, t, "bloc trop ancien").await; }
    let fresh = e.witness(13);
    let tx = e.tx_for(&fresh, None, e.value);
    assert!(e.mempool(&tx).is_ok(), "un bloc récent passe");
}

#[test]
fn the_python_oracle_vector_is_read_identically_by_rust() {
    let v: serde_json::Value = serde_json::from_str(include_str!("../interfaces/qrm1_vector.json")).unwrap();
    let ts = v["timestamp"].as_i64().unwrap();
    let price = v["price_e8"].as_i64().unwrap();
    assert_eq!(hex(&price_message(ts, price)), v["message"].as_str().unwrap());
    assert_eq!(hex(&price_digest(ts, price)), v["digest"].as_str().unwrap());
    let sig: Vec<u8> = (0..64).map(|i| u8::from_str_radix(&v["signature"].as_str().unwrap()[2 * i..2 * i + 2], 16).unwrap()).collect();
    let pk = oracle_secrets()[0].x_only_public_key().0;
    assert_eq!(hex(&pk.serialize()), v["pubkey"].as_str().unwrap());
    let sig = secp256k1::schnorr::Signature::from_slice(&sig).unwrap();
    secp256k1::SECP256K1.verify_schnorr(&sig, &secp256k1::Message::from_digest(price_digest(ts, price)), &pk).expect("signature Python valide pour secp256k1");
}

#[tokio::test]
async fn a_merged_block_proven_through_a_merkle_path_is_accepted() {
    let mut e = env(5).await;
    let base = e.tip;
    let a = 100u64.into();
    let b = 101u64.into();
    e.consensus.add_empty_utxo_valid_block_with_parents(a, vec![base]).await.unwrap();
    e.consensus.add_empty_utxo_valid_block_with_parents(b, vec![base]).await.unwrap();
    let merge = 102u64.into();
    e.consensus.add_empty_utxo_valid_block_with_parents(merge, vec![a, b]).await.unwrap();
    e.tip = merge;
    e.next_id = 103;
    for _ in 0..2 {
        let h = e.next_id.into();
        e.next_id += 1;
        e.consensus.add_empty_utxo_valid_block_with_parents(h, vec![e.tip]).await.unwrap();
        e.tip = h;
    }
    let cb = chain_block(&e.consensus, merge);
    assert_eq!(cb.mergeset.len(), 2, "le bloc de fusion absorbe deux blocs");
    let w = witness::build(&cb, 0, LO_BYTES as usize);
    assert_eq!(w.expected_commit, e.consensus.get_header(merge).unwrap().accepted_id_merkle_root);
    assert_eq!(w.depth, 1);
    let tx = e.tx_for(&w, None, e.value);
    assert!(e.mempool(&tx).is_ok(), "le parent choisi, prouvé par un chemin de profondeur 1, est refusé");
    let other = witness::build(&cb, 1, LO_BYTES as usize);
    assert_eq!(other.expected_commit, w.expected_commit, "l'autre feuille est bien dans la même commitment");
}

mod revue {
    use super::*;
    use kaspa_consensus_core::tx::TransactionOutput;

    #[tokio::test]
    async fn une_feuille_autre_que_le_parent_choisi_est_refusee() {
        let mut e = env(5).await;
        let base = e.tip;
        let (a, b, m) = (100u64.into(), 101u64.into(), 102u64.into());
        e.consensus.add_empty_utxo_valid_block_with_parents(a, vec![base]).await.unwrap();
        e.consensus.add_empty_utxo_valid_block_with_parents(b, vec![base]).await.unwrap();
        e.consensus.add_empty_utxo_valid_block_with_parents(m, vec![a, b]).await.unwrap();
        e.tip = m;
        e.next_id = 103;
        let w = witness::build(&chain_block(&e.consensus, m), 1, LO_BYTES as usize);
        let tx = e.tx_for(&w, None, e.value);
        assert!(e.mempool(&tx).is_err(), "la feuille 1 (pas le parent choisi) est acceptée : son blue_work ne correspond pas à l'horodatage du contexte");
    }

    #[tokio::test]
    async fn une_seconde_sortie_du_covenant_a_l_etat_forge_est_refusee() {
        let e = primed().await;
        let good = e.witness(8);
        let next = expected_next(&e.state, &good, subsidy_of(&good), work_of(&good), PRICE);
        let forged = AccState { sum_hp_dt: 1 << 50, sum_p_dt: 1 << 50, ..next };
        let sig = refresh_sigscript(&e.state, &good, &PriceBatch::honest(PRICE, good.ts as i64));
        let tx = refresh_tx_full(e.outpoint, &e.state, sig, e.value, vec![continuation(&next, e.value), continuation(&forged, 1_000_000_000)], true);
        let r = e.mempool(&tx);
        assert!(r.is_err(), "un second UTXO du même covenant, à l'état forgé, est accepté");
    }

    #[tokio::test]
    async fn la_continuation_garde_le_covenant() {
        let e = primed().await;
        let good = e.witness(8);
        let next = expected_next(&e.state, &good, subsidy_of(&good), work_of(&good), PRICE);
        let out = TransactionOutput::new(e.value, script_public_key_of(&acc_at(&next)));
        let tx = refresh_tx_with_outputs(e.outpoint, &e.state, &good, &PriceBatch::honest(PRICE, good.ts as i64), e.value, vec![out]);
        assert!(e.mempool(&tx).is_err(), "la continuation sans covenant est acceptée");
    }

    #[tokio::test]
    async fn un_long_intervalle_ne_bloque_pas_l_accumulateur() {
        set_k100(1_000_000_000);
        let mut e = env(10).await;
        let w1 = e.witness(3);
        e.accept(&w1).await;
        let w2 = e.witness(8);
        let tx = e.tx_for(&w2, None, e.value);
        let r = e.mempool(&tx);
        assert!(r.is_ok(), "un relevé après un long intervalle est refusé (débordement de subvention × dt × k100) : {r:?}");
    }

    #[tokio::test]
    async fn le_coupe_circuit_s_elargit_avec_le_temps() {
        set_jump_window(2);
        let mut e = env(12).await;
        let w1 = e.witness(3);
        e.accept(&w1).await;
        let near = e.witness(4);
        let t = e.tx_with_price(&near, None, e.value, &PriceBatch::honest(PRICE * 13 / 10, near.ts as i64));
        assert!(e.mempool(&t).is_err(), "un saut de 30 % en moins d'une fenêtre doit être refusé");
        let far = e.witness(11);
        let t = e.tx_with_price(&far, None, e.value, &PriceBatch::honest(PRICE * 13 / 10, far.ts as i64));
        let r = e.mempool(&t);
        assert!(r.is_ok(), "après plusieurs fenêtres, un niveau de prix durablement différent doit passer : {r:?}");
    }

    #[tokio::test]
    async fn le_covenant_ne_paie_pas_les_frais() {
        let e = primed().await;
        let good = e.witness(8);
        let tx = e.tx_for(&good, None, e.value - 1);
        assert!(e.mempool(&tx).is_err(), "un relevé qui prend des KAS au covenant est accepté : n'importe qui peut le vider par relevés répétés");
    }
}

#[tokio::test]
async fn hostile_mutants_of_an_honest_refresh_are_refused() {
    let e = primed().await;
    let good = e.witness(8);
    let honest = e.tx_for(&good, None, e.value);
    assert!(e.mempool(&honest).is_ok());
    let mut accepted = Vec::new();
    let mut total = 0;
    let sig_len = honest.inputs[0].signature_script.len();
    for pos in 0..sig_len {
        let mut tx = honest.clone();
        tx.inputs[0].signature_script[pos] ^= 0x01;
        tx.finalize();
        total += 1;
        if e.mempool(&tx).is_ok() {
            accepted.push(format!("sigscript[{pos}]"));
        }
    }
    let spk_len = honest.outputs[0].script_public_key.script().len();
    for pos in 0..spk_len {
        let mut tx = honest.clone();
        let mut script = honest.outputs[0].script_public_key.script().to_vec();
        script[pos] ^= 0x01;
        tx.outputs[0].script_public_key = kaspa_consensus_core::tx::ScriptPublicKey::new(0, script.into());
        tx.finalize();
        total += 1;
        if e.mempool(&tx).is_ok() {
            accepted.push(format!("spk[{pos}]"));
        }
    }
    for delta in [-1i64, 1] {
        let mut tx = honest.clone();
        tx.outputs[0].value = (tx.outputs[0].value as i64 + delta) as u64;
        tx.finalize();
        total += 1;
        if delta < 0 && e.mempool(&tx).is_ok() {
            accepted.push("valeur - 1".into());
        }
    }
    println!("{total} mutants, acceptés : {accepted:?}");
    assert!(accepted.is_empty(), "{} mutants sur {total} acceptés : {accepted:?}", accepted.len());
}
