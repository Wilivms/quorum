use kaspa_consensus::config::{Config, ConfigBuilder};
use kaspa_consensus::consensus::test_consensus::TestConsensus;
use kaspa_consensus::params::{ForkActivation, DEVNET_PARAMS};
use kaspa_consensus_core::api::ConsensusApi;
use kaspa_consensus_core::header::Header;
use kaspa_consensus_core::muhash::MuHashExtensions;
use kaspa_consensus_core::tx::{ScriptPublicKey, TransactionOutpoint, UtxoEntry};
use kaspa_hashes::Hash;
use kaspa_muhash::MuHash;
use quorum_tx::witness::{ChainBlock, MergedBlock};
use silverscript_abi::{encode_contract_entry_sig_script, ArtifactValue, SilAbiArtifact};
use silverscript_lang::compiler::{compile_to_sil_abi_artifact_with_options, CompileOptions};

pub const ACCUMULATOR_SOURCE: &str = include_str!("../contracts/accumulator.sil");

pub fn compile(source: &str, args: &[ArtifactValue]) -> SilAbiArtifact {
    compile_to_sil_abi_artifact_with_options(source, args, CompileOptions::default()).expect("compilation")
}

pub fn bytecode(a: &SilAbiArtifact) -> Vec<u8> {
    a.contracts.values().next().unwrap().compiled.bytecode.clone()
}

pub fn sigscript(a: &SilAbiArtifact, entry: &str, args: &[ArtifactValue]) -> Vec<u8> {
    let name = a.contracts.keys().next().unwrap().clone();
    encode_contract_entry_sig_script(a, &name, entry, args).expect("sigscript")
}

pub fn config_with(initial: &[(TransactionOutpoint, UtxoEntry)], finality: Option<u64>) -> Config {
    ConfigBuilder::new(DEVNET_PARAMS)
        .skip_proof_of_work()
        .edit_consensus_params(|params| {
            let mut ms = MuHash::new();
            initial.iter().for_each(|(o, u)| ms.add_utxo(o, u));
            params.genesis.utxo_commitment = ms.finalize();
            params.genesis.hash = Header::from(&params.genesis).hash;
            params.coinbase_maturity = 0;
            params.crescendo_activation = ForkActivation::always();
            if let Some(f) = finality {
                params.blockrate.finality_depth = f;
            }
        })
        .build()
}

pub fn start(config: &Config, initial: &[(TransactionOutpoint, UtxoEntry)]) -> TestConsensus {
    let consensus = TestConsensus::new(config);
    let mut ms = MuHash::new();
    consensus.append_imported_pruning_point_utxos(initial, &mut ms);
    consensus.import_pruning_point_utxo_set(config.genesis.hash, ms).unwrap();
    std::mem::forget(consensus.init());
    consensus
}

pub fn chain_block(consensus: &TestConsensus, hash: Hash) -> ChainBlock {
    let header = consensus.get_header(hash).unwrap();
    let gd = consensus.get_ghostdag_data(hash).unwrap();
    let parent = gd.selected_parent;
    let parent_header = consensus.get_header(parent).unwrap();
    let lane = consensus.seq_commit_lane_proof(hash, Hash::from_bytes([0; 32]));
    let merged = |h: Hash| MergedBlock {
        hash: h,
        blue_work_be: consensus.get_header(h).unwrap().blue_work.to_be_bytes(),
        coinbase_payload: consensus.get_block(h).unwrap().transactions[0].payload.clone(),
    };
    let others = gd.mergeset_blues.iter().chain(gd.mergeset_reds.iter()).filter(|h| **h != parent).map(|h| merged(*h)).collect();
    let mergeset = quorum_tx::witness::consensus_order(merged(parent), others);
    ChainBlock {
        hash,
        parent_commit: lane.parent_seq_commit,
        inactivity_shortcut: lane.inactivity_shortcut,
        lanes_root: lane.lanes_root,
        parent_timestamp: parent_header.timestamp,
        daa_score: header.daa_score,
        blue_score: header.blue_score,
        mergeset,
    }
}

pub fn script_public_key_of(a: &SilAbiArtifact) -> ScriptPublicKey {
    kaspa_txscript::pay_to_script_hash_script(&bytecode(a))
}

use kaspa_consensus_core::subnets::SUBNETWORK_ID_NATIVE;
use kaspa_consensus_core::tx::{
    ComputeCommit, CovenantBinding, Transaction, TransactionInput, TransactionOutput,
};
use quorum_tx::witness::Witness;

pub const COV: [u8; 32] = [7; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccState {
    pub ts: i64,
    pub work: i64,
    pub blue_score: i64,
    pub sum_dt: i64,
    pub sum_h_dt: i64,
    pub last_h: i64,
    pub sum_p_dt: i64,
    pub sum_hp_dt: i64,
    pub last_price: i64,
    pub cp_ts: i64,
    pub cp_work: i64,
    pub rate_cur: i64,
    pub rate_prev: i64,
    pub last_price_end: i64,
}

pub const LO_BYTES: i64 = 0;
pub const MS_PER_UNIT: i64 = 1;

#[derive(Clone, Copy, Debug)]
pub struct Net {
    pub lo_bytes: i64,
    pub ms_per_unit: i64,
    pub acc_cov: [u8; 32],
    pub vault_cov: [u8; 32],
    pub oracle: Option<[u8; 32]>,
    pub deployer: Option<[u8; 32]>,
    pub miner: Option<[u8; 32]>,
}

pub const TEST_NET: Net = Net { lo_bytes: LO_BYTES, ms_per_unit: MS_PER_UNIT, acc_cov: COV, vault_cov: [6; 32], oracle: None, deployer: None, miner: None };

thread_local! {
    static NET_CELL: std::cell::Cell<Net> = const { std::cell::Cell::new(TEST_NET) };
}

pub fn net() -> Net {
    NET_CELL.with(|c| c.get())
}

pub fn set_net(n: Net) {
    NET_CELL.with(|c| c.set(n));
}

thread_local! {
    static K100_CELL: std::cell::Cell<i64> = const { std::cell::Cell::new(1000) };
    static JUMP_WINDOW_CELL: std::cell::Cell<i64> = const { std::cell::Cell::new(1000) };
    static CP_PERIOD_CELL: std::cell::Cell<i64> = const { std::cell::Cell::new(3) };
}

pub fn cp_period() -> i64 {
    CP_PERIOD_CELL.with(|c| c.get())
}

pub fn set_cp_period(v: i64) {
    CP_PERIOD_CELL.with(|c| c.set(v));
}

pub fn jump_window() -> i64 {
    JUMP_WINDOW_CELL.with(|c| c.get())
}

pub fn set_jump_window(v: i64) {
    JUMP_WINDOW_CELL.with(|c| c.set(v));
}

pub fn k100() -> i64 {
    K100_CELL.with(|c| c.get())
}

pub fn set_k100(v: i64) {
    K100_CELL.with(|c| c.set(v));
}

pub fn oracle_secrets() -> Vec<secp256k1::Keypair> {
    (1u8..=7).map(|i| secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &[i; 32]).unwrap()).collect()
}

pub fn oracle_pubkey() -> ArtifactValue {
    ArtifactValue::Bytes(net().oracle.unwrap_or_else(|| oracle_secrets()[0].x_only_public_key().0.serialize()).to_vec())
}

pub fn state_args(s: &AccState) -> Vec<ArtifactValue> {
    let mut v: Vec<ArtifactValue> =
        [s.ts, s.work, s.blue_score, s.sum_dt, s.sum_h_dt, s.last_h, s.sum_p_dt, s.sum_hp_dt, s.last_price, s.cp_ts, s.cp_work, s.rate_cur, s.rate_prev, s.last_price_end, net().lo_bytes, net().ms_per_unit, k100(), jump_window(), cp_period()]
            .into_iter()
            .map(ArtifactValue::Int)
            .collect();
    v.push(oracle_pubkey());
    v
}

pub fn price_message(price_ts: i64, start: i64, price: i64) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut m = b"QRM1\x01tn10".to_vec();
    m.extend((price_ts as u64).to_le_bytes());
    m.push(1);
    m.extend(Sha256::digest(b"quorum-feed:KAS$"));
    m.extend((start as u64).to_le_bytes());
    m.extend((price as u64).to_le_bytes());
    m
}

pub fn price_digest(price_ts: i64, start: i64, price: i64) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(price_message(price_ts, start, price)).into()
}

pub fn sign_price(signer: usize, price_ts: i64, start: i64, price: i64) -> ArtifactValue {
    let msg = secp256k1::Message::from_digest(price_digest(price_ts, start, price));
    ArtifactValue::Bytes(oracle_secrets()[signer].sign_schnorr(msg).as_ref().to_vec())
}

#[derive(Clone)]
pub struct PriceBatch {
    pub price: i64,
    pub price_ts: i64,
    pub signer: usize,
    pub signed_price: i64,
    pub signed_ts: i64,
    pub signature: Option<Vec<u8>>,
    pub start: Option<i64>,
    pub signed_start: Option<i64>,
}

impl PriceBatch {
    pub fn honest(price: i64, price_ts: i64) -> Self {
        Self { price, price_ts, signer: 0, signed_price: price, signed_ts: price_ts, signature: None, start: None, signed_start: None }
    }

    pub fn start_after(&self, prev: &AccState) -> i64 {
        self.start.unwrap_or(if prev.last_price_end > 0 { prev.last_price_end } else { self.price_ts - 1 })
    }
}

pub fn acc_at(s: &AccState) -> SilAbiArtifact {
    compile(ACCUMULATOR_SOURCE, &state_args(s))
}

pub fn refresh_args(w: &Witness, p: &PriceBatch, start: i64) -> Vec<ArtifactValue> {
    vec![
        ArtifactValue::Bytes(w.block_hash.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.parent_commit.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.activity_root.as_bytes().to_vec()),
        ArtifactValue::Int(w.ts as i64),
        ArtifactValue::Int(w.daa as i64),
        ArtifactValue::Int(w.blue_score as i64),
        ArtifactValue::Bytes(w.merged_hash.as_bytes().to_vec()),
        ArtifactValue::Bytes(w.work_hi.clone()),
        ArtifactValue::Bytes(w.work_lo.clone()),
        ArtifactValue::Bytes(w.payload.clone()),
        ArtifactValue::Bytes(w.path.clone()),
        ArtifactValue::Int(w.depth as i64),
        ArtifactValue::Int(p.price),
        ArtifactValue::Int(p.price_ts),
        ArtifactValue::Int(start),
        p.signature.clone().map(ArtifactValue::Bytes).unwrap_or_else(|| sign_price(p.signer, p.signed_ts, p.signed_start.unwrap_or(start), p.signed_price)),
    ]
}

pub fn push_data(data: &[u8]) -> Vec<u8> {
    kaspa_txscript::script_builder::ScriptBuilder::new().add_data(data).unwrap().drain()
}

pub fn expected_next(prev: &AccState, w: &Witness, subsidy: i64, work: i64, price: i64) -> AccState {
    let mut next = AccState { ts: w.ts as i64, work, blue_score: w.blue_score as i64, last_price: price, last_price_end: w.ts as i64 / net().ms_per_unit, ..*prev };
    if prev.ts == 0 {
        next.cp_ts = w.ts as i64;
        next.cp_work = work;
    }
    if prev.ts > 0 {
        let dt = (w.ts as i64 - prev.ts) / net().ms_per_unit;
        let dw = work - prev.work;
        let h = (subsidy * k100() / 100) * dt / dw;
        next.sum_dt = prev.sum_dt + dt;
        next.sum_h_dt = prev.sum_h_dt + h * dt;
        next.last_h = h;
        next.sum_p_dt = prev.sum_p_dt + price * dt;
        next.sum_hp_dt = prev.sum_hp_dt + (price * (h / 1000) / 100_000) * dt;
        let span = (w.ts as i64 - prev.cp_ts) / net().ms_per_unit;
        if span >= cp_period() {
            next.rate_prev = prev.rate_cur;
            next.rate_cur = (work - prev.cp_work) * 1000 / span;
            next.cp_ts = w.ts as i64;
            next.cp_work = work;
        }
    }
    next
}

pub fn continuation(next: &AccState, value: u64) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&acc_at(next)), Some(CovenantBinding::new(0, Hash::from_bytes(net().acc_cov))))
}

pub fn refresh_tx(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    next: &AccState,
    w: &Witness,
    p: &PriceBatch,
    value_in: u64,
    value_out: u64,
) -> Transaction {
    refresh_tx_with_outputs(outpoint, prev, w, p, value_in, vec![continuation(next, value_out)])
}

pub const FUNDER_VALUE: u64 = 50_000_000_000;

pub fn funder_outpoint() -> TransactionOutpoint {
    TransactionOutpoint::new(kaspa_consensus_core::tx::TransactionId::from_bytes([8; 32]), 0)
}

pub fn funder_entry() -> UtxoEntry {
    UtxoEntry::new(FUNDER_VALUE, ScriptPublicKey::from_vec(0, vec![0x51]), 0, false, None)
}

pub fn commit_storage_mass(tx: &mut Transaction, entries: Vec<UtxoEntry>) {
    use kaspa_consensus_core::mass::MassCalculator;
    use kaspa_consensus_core::tx::PopulatedTransaction;
    let calc = MassCalculator::new_with_consensus_params(&DEVNET_PARAMS);
    let m = calc.calc_contextual_masses(&PopulatedTransaction::new(tx, entries)).expect("masse").storage_mass;
    tx.set_mass(m);
}

pub fn acc_entry(prev: &AccState, value: u64) -> UtxoEntry {
    UtxoEntry::new(value, script_public_key_of(&acc_at(prev)), 0, false, Some(Hash::from_bytes(net().acc_cov)))
}

pub fn refresh_tx_with_outputs(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    w: &Witness,
    p: &PriceBatch,
    value_in: u64,
    outputs: Vec<TransactionOutput>,
) -> Transaction {
    let sig = refresh_sigscript(prev, w, p);
    refresh_tx_full(outpoint, prev, sig, value_in, outputs, false)
}

pub fn refresh_tx_full(
    outpoint: TransactionOutpoint,
    prev: &AccState,
    sig: Vec<u8>,
    value_in: u64,
    outputs: Vec<TransactionOutput>,
    with_funder: bool,
) -> Transaction {
    let mut inputs = vec![TransactionInput::new_with_mass(outpoint, sig, 0, ComputeCommit::ComputeBudget(500.into()))];
    let mut entries = vec![acc_entry(prev, value_in)];
    if with_funder {
        inputs.push(TransactionInput::new_with_mass(funder_outpoint(), vec![], 0, ComputeCommit::ComputeBudget(1.into())));
        entries.push(funder_entry());
    }
    let mut tx = Transaction::new(1, inputs, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]);
    commit_storage_mass(&mut tx, entries);
    tx.finalize();
    tx
}

pub fn refresh_sigscript(prev: &AccState, w: &Witness, p: &PriceBatch) -> Vec<u8> {
    let acc_in = acc_at(prev);
    let mut sig = sigscript(&acc_in, "refresh", &refresh_args(w, p, p.start_after(prev)));
    sig.extend(push_data(&bytecode(&acc_in)));
    sig
}

use kaspa_consensus_core::blockstatus::BlockStatus;
use kaspa_consensus_core::tx::TransactionId;
use quorum_tx::witness;

pub const START: AccState = AccState { ts: 0, work: 0, blue_score: 0, sum_dt: 0, sum_h_dt: 0, last_h: 0, sum_p_dt: 0, sum_hp_dt: 0, last_price: 0, cp_ts: 0, cp_work: 0, rate_cur: 0, rate_prev: 0, last_price_end: 0 };
pub const PRICE: i64 = 2_586_000;

pub struct Env {
    pub consensus: kaspa_consensus::consensus::test_consensus::TestConsensus,
    pub tip: kaspa_hashes::Hash,
    pub next_id: u64,
    pub outpoint: TransactionOutpoint,
    pub state: AccState,
    pub value: u64,
    pub funder: TransactionOutpoint,
    pub funder_value: u64,
}

pub async fn env(blocks: u64) -> Env {
    env_with(blocks, None).await
}

pub async fn env_with(blocks: u64, finality: Option<u64>) -> Env {
    env_extra(blocks, finality, vec![]).await
}

pub async fn env_extra(blocks: u64, finality: Option<u64>, extra: Vec<(TransactionOutpoint, UtxoEntry)>) -> Env {
    let acc = acc_at(&START);
    let outpoint = TransactionOutpoint::new(TransactionId::from_bytes([9; 32]), 0);
    let entry = UtxoEntry::new(1_000_000_000, script_public_key_of(&acc), 0, false, Some(kaspa_hashes::Hash::from_bytes(COV)));
    let mut initial = vec![(outpoint, entry), (funder_outpoint(), funder_entry())];
    initial.extend(extra);
    let config = config_with(&initial, finality);
    let consensus = start(&config, &initial);
    let mut tip = config.genesis.hash;
    for i in 1..=blocks {
        let h = i.into();
        consensus.add_empty_utxo_valid_block_with_parents(h, vec![tip]).await.unwrap();
        tip = h;
    }
    Env { consensus, tip, next_id: blocks + 1, outpoint, state: START, value: 1_000_000_000, funder: funder_outpoint(), funder_value: FUNDER_VALUE }
}

pub fn subsidy_of(w: &witness::Witness) -> i64 {
    i64::from_le_bytes(w.payload[8..16].try_into().unwrap())
}

pub fn work_of(w: &witness::Witness) -> i64 {
    let mut v = 0i64;
    for b in &w.work_hi {
        v = v * 256 + *b as i64;
    }
    v
}

impl Env {
    pub fn witness(&self, block: u64) -> witness::Witness {
        witness::build(&chain_block(&self.consensus, block.into()), 0, LO_BYTES as usize)
    }

    pub fn tx_for(&self, w: &witness::Witness, claimed: Option<AccState>, value_out: u64) -> kaspa_consensus_core::tx::Transaction {
        self.tx_with_price(w, claimed, value_out, &PriceBatch::honest(PRICE, w.ts as i64))
    }

    pub fn tx_with_price(&self, w: &witness::Witness, claimed: Option<AccState>, value_out: u64, p: &PriceBatch) -> kaspa_consensus_core::tx::Transaction {
        let next = claimed.unwrap_or_else(|| expected_next(&self.state, w, subsidy_of(w), work_of(w), p.price));
        refresh_tx(self.outpoint, &self.state, &next, w, p, self.value, value_out)
    }

    pub fn mempool(&self, tx: &kaspa_consensus_core::tx::Transaction) -> Result<(), String> {
        use kaspa_consensus_core::api::args::TransactionValidationArgs;
        let mut m = kaspa_consensus_core::tx::MutableTransaction::from_tx(tx.clone());
        self.consensus.validate_mempool_transaction(&mut m, &TransactionValidationArgs::default()).map_err(|e| e.to_string())
    }

    pub async fn mine(&mut self, txs: Vec<kaspa_consensus_core::tx::Transaction>) -> Result<BlockStatus, String> {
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

    pub async fn accept(&mut self, w: &witness::Witness) {
        self.accept_price(w, PRICE).await;
    }

    pub async fn accept_price(&mut self, w: &witness::Witness, price: i64) {
        let tx = self.tx_with_price(w, None, self.value, &PriceBatch::honest(price, w.ts as i64));
        self.mempool(&tx).expect("mempool");
        let st = self.mine(vec![tx.clone()]).await.expect("block");
        assert!(matches!(st, BlockStatus::StatusUTXOValid), "{st:?}");
        self.state = expected_next(&self.state, w, subsidy_of(w), work_of(w), price);
        self.outpoint = TransactionOutpoint::new(tx.id(), 0);
    }

}

pub async fn refused(e: &mut Env, tx: kaspa_consensus_core::tx::Transaction, what: &str) {
    match e.mempool(&tx) {
        Ok(()) => panic!("{what} : accepté par le mempool"),
        Err(m) => assert!(m.contains("signature script") || m.contains("ovenant"), "{what} : refusé par le mempool pour une autre raison : {m}"),
    }
    match e.mine(vec![tx]).await {
        Err(reason) => assert!(reason.contains("SignatureInvalid") || reason.contains("Covenant"), "{what} : refusé pour une raison inattendue : {reason}"),
        Ok(st) => assert!(!matches!(st, BlockStatus::StatusUTXOValid), "{what} : accepté dans un bloc ({st:?})"),
    }
}

pub async fn primed() -> Env {
    let mut e = env(10).await;
    let w = e.witness(3);
    e.accept(&w).await;
    e
}


pub const COLLAR_SOURCE: &str = include_str!("../contracts/collar.sil");
pub const VAULT_COV: [u8; 32] = [6; 32];
pub const VAULT_STUB_SOURCE: &str = "pragma silverscript ^0.1.0;\ncontract VaultStub() {\n    entry receive() {\n        require(OpAuthOutputCount(this.activeInputIndex) == 1);\n        int o = OpAuthOutputIdx(this.activeInputIndex, 0);\n        require(tx.outputs[o].scriptPubKey == tx.inputs[this.activeInputIndex].scriptPubKey);\n    }\n}\n";

pub fn miner_key() -> secp256k1::Keypair {
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &[42; 32]).unwrap()
}

pub fn miner_xonly() -> [u8; 32] {
    net().miner.unwrap_or_else(|| miner_key().x_only_public_key().0.serialize())
}

pub fn template_parts(a: &SilAbiArtifact) -> ([u8; 32], i64, i64) {
    let c = a.contracts.values().next().unwrap();
    let span = &c.compiled.state_span;
    let total = c.compiled.bytecode.len();
    (c.compiled.template_hash, span.offset as i64, (total - span.offset - span.len) as i64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terms {
    pub notional: i64,
    pub floor_hp: i64,
    pub cap_hp: i64,
    pub tenor: i64,
    pub window: i64,
    pub w0_dt: i64,
    pub w0_p_dt: i64,
    pub w0_hp_dt: i64,
    pub put_coll: i64,
    pub called_at: i64,
    pub called_side: i64,
    pub proven: i64,
}

impl Terms {
    pub fn written_at(acc: &AccState, notional: i64, floor_hp: i64, cap_hp: i64, tenor: i64, put_coll: i64) -> Self {
        Terms {
            notional,
            floor_hp,
            cap_hp,
            tenor,
            window: 2,
            w0_dt: acc.sum_dt,
            w0_p_dt: acc.sum_p_dt,
            w0_hp_dt: acc.sum_hp_dt,
            put_coll,
            called_at: 0,
            called_side: 0,
            proven: 1,
        }
    }
}

pub fn collar_args(t: &Terms) -> Vec<ArtifactValue> {
    let (tpl, pre, suf) = template_parts(&acc_at(&START));
    let mut v = vec![
        ArtifactValue::Bytes(net().acc_cov.to_vec()),
        ArtifactValue::Bytes(tpl.to_vec()),
        ArtifactValue::Int(pre),
        ArtifactValue::Int(suf),
        ArtifactValue::Bytes(miner_xonly().to_vec()),
        ArtifactValue::Bytes(net().vault_cov.to_vec()),
    ];
    v.extend(
        [t.notional, t.floor_hp, t.cap_hp, t.tenor, t.window, t.w0_dt, t.w0_p_dt, t.w0_hp_dt, t.put_coll, t.called_at, t.called_side, t.proven]
            .into_iter()
            .map(ArtifactValue::Int),
    );
    v
}

pub fn collar_at(t: &Terms) -> SilAbiArtifact {
    compile(COLLAR_SOURCE, &collar_args(t))
}

pub fn vault_stub() -> SilAbiArtifact {
    compile(VAULT_STUB_SOURCE, &[])
}

pub fn spk_with_redeem(a: &SilAbiArtifact, entry: &str, args: &[ArtifactValue]) -> Vec<u8> {
    let mut sig = sigscript(a, entry, args);
    sig.extend(push_data(&bytecode(a)));
    sig
}

pub fn avg(acc: &AccState, t: &Terms) -> (i64, i64, i64) {
    let elapsed = acc.sum_dt - t.w0_dt;
    ((acc.sum_hp_dt - t.w0_hp_dt) / elapsed, (acc.sum_p_dt - t.w0_p_dt) / elapsed, elapsed)
}

pub fn spot_hp(acc: &AccState) -> i64 {
    acc.last_price * (acc.last_h / 1000) / 100_000
}

pub fn raw_legs(t: &Terms, hp: i64, p: i64) -> (i64, i64) {
    let put = if hp < t.floor_hp { (t.floor_hp - hp) * 100_000_000 / p * t.notional } else { 0 };
    let call = if hp > t.cap_hp { (hp - t.cap_hp) * 100_000_000 / p * t.notional } else { 0 };
    (put, call)
}

pub fn estimate(t: &Terms, acc: &AccState) -> (i64, i64) {
    let (avg_hp, avg_p, elapsed) = avg(acc, t);
    let e = elapsed.min(t.tenor);
    let rest = t.tenor - e;
    ((avg_hp * e + spot_hp(acc) * rest) / t.tenor, (avg_p * e + acc.last_price * rest) / t.tenor)
}

pub fn split(t: &Terms, value: i64, put: i64, call: i64) -> (i64, i64) {
    let call_coll = value - t.put_coll;
    let put_paid = put.min(t.put_coll);
    let call_paid = call.min(call_coll);
    (call_coll - call_paid + put_paid, t.put_coll - put_paid + call_paid)
}

pub fn observe_sigscript(acc: &AccState) -> Vec<u8> {
    spk_with_redeem(&acc_at(acc), "observe", &[])
}

pub struct CollarUtxo {
    pub cov: Hash,
    pub outpoint: TransactionOutpoint,
    pub terms: Terms,
    pub value: u64,
}

pub struct VaultUtxo {
    pub outpoint: TransactionOutpoint,
    pub value: u64,
}

pub fn collar_entry(c: &CollarUtxo) -> UtxoEntry {
    UtxoEntry::new(c.value, script_public_key_of(&collar_at(&c.terms)), 0, false, Some(c.cov))
}

pub fn vault_entry(v: &VaultUtxo) -> UtxoEntry {
    UtxoEntry::new(v.value, script_public_key_of(&vault_stub()), 0, false, Some(Hash::from_bytes(VAULT_COV)))
}

pub fn miner_output(value: u64) -> TransactionOutput {
    let pk = kaspa_txscript::pay_to_address_script(&kaspa_addresses::Address::new(
        kaspa_addresses::Prefix::Testnet,
        kaspa_addresses::Version::PubKey,
        &miner_xonly(),
    ));
    TransactionOutput::new(value, pk)
}

pub fn build(inputs: Vec<(TransactionOutpoint, Vec<u8>, u16)>, entries: Vec<UtxoEntry>, outputs: Vec<TransactionOutput>) -> Transaction {
    let ins = inputs
        .into_iter()
        .map(|(o, sig, budget)| TransactionInput::new_with_mass(o, sig, 0, ComputeCommit::ComputeBudget(budget.into())))
        .collect();
    let mut tx = Transaction::new(1, ins, outputs, 0, SUBNETWORK_ID_NATIVE, 0, vec![]);
    commit_storage_mass(&mut tx, entries);
    tx.finalize();
    tx
}

pub fn acc_continuation(acc: &AccState, value: u64, authorizing: u16) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&acc_at(acc)), Some(CovenantBinding::new(authorizing, Hash::from_bytes(net().acc_cov))))
}

pub fn vault_continuation(value: u64, authorizing: u16) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&vault_stub()), Some(CovenantBinding::new(authorizing, Hash::from_bytes(VAULT_COV))))
}

pub fn collar_continuation(t: &Terms, value: u64, authorizing: u16, cov: Hash) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&collar_at(t)), Some(CovenantBinding::new(authorizing, cov)))
}

pub fn anyone() -> ScriptPublicKey {
    ScriptPublicKey::from_vec(0, vec![0x51])
}

pub async fn write_collar(e: &mut Env, terms: Terms, value: u64) -> CollarUtxo {
    use kaspa_consensus_core::hashing::covenant_id::covenant_id;
    let mut out = TransactionOutput::new(value, script_public_key_of(&collar_at(&terms)));
    let cov = covenant_id(e.funder, std::iter::once((0u32, &out)));
    out.covenant = Some(CovenantBinding::new(0, cov));
    let change = TransactionOutput::new(e.funder_value - value, anyone());
    let tx = build(vec![(e.funder, vec![], 1)], vec![UtxoEntry::new(e.funder_value, anyone(), 0, false, None)], vec![out, change]);
    e.mempool(&tx).expect("création du collar");
    let st = e.mine(vec![tx.clone()]).await.expect("bloc");
    assert!(matches!(st, BlockStatus::StatusUTXOValid));
    e.funder = TransactionOutpoint::new(tx.id(), 1);
    e.funder_value -= value;
    CollarUtxo { cov, outpoint: TransactionOutpoint::new(tx.id(), 0), terms, value }
}

pub fn settle_tx(e: &Env, c: &CollarUtxo, v: &VaultUtxo, entry: &str, to_miner: i64, to_vault: i64) -> Transaction {
    let mut outputs = vec![acc_continuation(&e.state, e.value, 0), vault_continuation(v.value + to_vault as u64, 2)];
    if to_miner > 0 {
        outputs.push(miner_output(to_miner as u64));
    }
    let args = vec![ArtifactValue::Int(0), ArtifactValue::Int(2), ArtifactValue::Int(2)];
    build(
        vec![
            (e.outpoint, observe_sigscript(&e.state), 50),
            (c.outpoint, spk_with_redeem(&collar_at(&c.terms), entry, &args), 200),
            (v.outpoint, spk_with_redeem(&vault_stub(), "receive", &[]), 10),
        ],
        vec![acc_entry(&e.state, e.value), collar_entry(c), vault_entry(v)],
        outputs,
    )
}

pub fn collar_keep_tx(e: &Env, c: &CollarUtxo, entry: &str, args: Vec<ArtifactValue>, next: &Terms, add: u64) -> Transaction {
    let mut inputs = vec![
        (e.outpoint, observe_sigscript(&e.state), 50),
        (c.outpoint, spk_with_redeem(&collar_at(&c.terms), entry, &args), 200),
    ];
    let mut entries = vec![acc_entry(&e.state, e.value), collar_entry(c)];
    let mut outputs = vec![acc_continuation(&e.state, e.value, 0), collar_continuation(next, c.value + add, 1, c.cov)];
    if add > 0 {
        inputs.push((e.funder, vec![], 1));
        entries.push(UtxoEntry::new(e.funder_value, anyone(), 0, false, None));
        outputs.push(TransactionOutput::new(e.funder_value - add, anyone()));
    }
    build(inputs, entries, outputs)
}

pub const SHARE_SOURCE: &str = include_str!("../contracts/share.sil");
pub const SHARE_UTXO_VALUE: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShareState {
    pub amount: i64,
    pub owner: [u8; 32],
    pub scheme: u8,
}

pub fn share_args(s: &ShareState) -> Vec<ArtifactValue> {
    vec![
        ArtifactValue::Int(s.amount),
        ArtifactValue::Bytes(s.owner.to_vec()),
        ArtifactValue::Byte(s.scheme),
        ArtifactValue::Byte(0),
        ArtifactValue::Bytes(vec![0; 32]),
        ArtifactValue::Bytes(vec![0; 32]),
    ]
}

pub fn share_at(s: &ShareState) -> SilAbiArtifact {
    compile(SHARE_SOURCE, &share_args(s))
}

pub fn share_entry(s: &ShareState, cov: [u8; 32]) -> UtxoEntry {
    UtxoEntry::new(SHARE_UTXO_VALUE, script_public_key_of(&share_at(s)), 0, false, Some(Hash::from_bytes(cov)))
}

pub fn share_output(s: &ShareState, cov: [u8; 32], authorizing: u16, value: u64) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&share_at(s)), Some(CovenantBinding::new(authorizing, Hash::from_bytes(cov))))
}

pub fn transfer_args(outs: &[ShareState], witness: Vec<u8>) -> Vec<ArtifactValue> {
    vec![
        ArtifactValue::Array(outs.iter().map(|o| ArtifactValue::Int(o.amount)).collect()),
        ArtifactValue::Array(outs.iter().map(|o| ArtifactValue::Bytes(o.owner.to_vec())).collect()),
        ArtifactValue::Bytes(outs.iter().map(|o| o.scheme).collect()),
        ArtifactValue::Bytes(witness),
    ]
}

pub fn keypair(seed: u8) -> secp256k1::Keypair {
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &[seed; 32]).unwrap()
}

pub fn xonly(k: &secp256k1::Keypair) -> [u8; 32] {
    k.x_only_public_key().0.serialize()
}

pub fn tx_signature(tx: &Transaction, entries: &[UtxoEntry], idx: usize, k: &secp256k1::Keypair) -> Vec<u8> {
    use kaspa_consensus_core::hashing::sighash_type::SIG_HASH_ALL;
    let populated = kaspa_consensus_core::tx::PopulatedTransaction::new(tx, entries.to_vec());
    let full = kaspa_consensus_core::sign::sign_input(&populated, idx, &k.secret_bytes(), SIG_HASH_ALL);
    full[1..].to_vec()
}

pub const ROUTER_SOURCE: &str = include_str!("../contracts/router.sil");
pub const INBOX_SOURCE: &str = include_str!("../contracts/inbox.sil");
pub const BUCKET_DAA: i64 = 5;
pub const ROUTER_MAX_FEE: i64 = 1_000_000;

pub fn inbox_at(router_cov: [u8; 32]) -> SilAbiArtifact {
    compile(INBOX_SOURCE, &[ArtifactValue::Bytes(router_cov.to_vec())])
}

pub fn inbox_parts() -> (Vec<u8>, Vec<u8>) {
    let a = bytecode(&inbox_at([0x11; 32]));
    let b = bytecode(&inbox_at([0x22; 32]));
    let start = a.iter().zip(b.iter()).position(|(x, y)| x != y).unwrap();
    (a[..start].to_vec(), a[start + 32..].to_vec())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouterState {
    pub miner: [u8; 32],
    pub bucket_start: i64,
    pub cur: i64,
    pub prev: i64,
    pub collar_cov: [u8; 32],
}

pub fn router_at(s: &RouterState) -> SilAbiArtifact {
    let (pre, suf) = inbox_parts();
    compile(
        ROUTER_SOURCE,
        &[
            ArtifactValue::Bytes(pre),
            ArtifactValue::Bytes(suf),
            ArtifactValue::Int(BUCKET_DAA),
            ArtifactValue::Int(ROUTER_MAX_FEE),
            ArtifactValue::Bytes(s.miner.to_vec()),
            ArtifactValue::Int(s.bucket_start),
            ArtifactValue::Int(s.cur),
            ArtifactValue::Int(s.prev),
            ArtifactValue::Bytes(s.collar_cov.to_vec()),
        ],
    )
}

pub fn router_collect_next(s: &RouterState, sum: i64, daa: i64) -> RouterState {
    let mut n = RouterState { cur: s.cur + sum, ..*s };
    if daa >= s.bucket_start + BUCKET_DAA {
        n.prev = if daa >= s.bucket_start + 2 * BUCKET_DAA { 0 } else { s.cur };
        n.cur = sum;
        n.bucket_start = daa;
    }
    n
}

impl Env {
    pub async fn mine_paying(&mut self, spk: &ScriptPublicKey) -> Hash {
        use kaspa_consensus_core::coinbase::MinerData;
        let h: Hash = self.next_id.into();
        self.next_id += 1;
        let block = self.consensus.build_utxo_valid_block_with_parents(h, vec![self.tip], MinerData::new(spk.clone(), vec![]), vec![]);
        let st = self.consensus.validate_and_insert_block(block.to_immutable()).virtual_state_task.await.unwrap();
        assert!(matches!(st, BlockStatus::StatusUTXOValid));
        self.tip = h;
        h
    }

    pub fn coinbase_outputs_to(&self, spk: &ScriptPublicKey, _blocks: &[Hash]) -> Vec<(TransactionOutpoint, UtxoEntry)> {
        let mut out: Vec<_> = self
            .consensus
            .get_virtual_utxos(None, 1_000_000, false)
            .into_iter()
            .filter(|(_, e)| e.is_coinbase && &e.script_public_key == spk)
            .collect();
        out.sort_by_key(|(o, _)| (o.transaction_id, o.index));
        out.truncate(4);
        out
    }
}

pub fn trace_input(tx: &Transaction, entries: Vec<UtxoEntry>, idx: usize) -> (String, Vec<String>) {
    use kaspa_consensus_core::hashing::sighash::SigHashReusedValuesUnsync;
    use kaspa_consensus_core::tx::{PopulatedTransaction, VerifiableTransaction};
    use kaspa_txscript::{caches::Cache, covenants::CovenantsContext, EngineCtx, EngineFlags, TxScriptEngine};
    let populated = PopulatedTransaction::new(tx, entries);
    let cov = CovenantsContext::from_tx(&populated).expect("contexte covenant");
    let reused = SigHashReusedValuesUnsync::new();
    let cache = Cache::new(100);
    let mut trace = Vec::new();
    let res = {
        let mut vm = TxScriptEngine::from_transaction_input(
            &populated,
            &tx.inputs[idx],
            idx,
            populated.utxo(idx).unwrap(),
            EngineCtx::new(&cache).with_reused(&reused).with_covenants_ctx(&cov),
            EngineFlags { sigop_script_units: 0.into() },
        )
        .with_opcode_execution_log_buffer(&mut trace);
        vm.execute()
    };
    let t = String::from_utf8_lossy(&trace).to_string();
    let ops: Vec<String> = t.lines().filter_map(|l| l.split("Executing opcode: ").nth(1).map(|s| s.split(',').next().unwrap_or("").to_string())).collect();
    (format!("{res:?}"), ops[ops.len().saturating_sub(30)..].to_vec())
}

pub const VAULT_SOURCE: &str = include_str!("../contracts/vault.sil");
pub const QSEN: [u8; 32] = [0x51; 32];
pub const QJUN: [u8; 32] = [0x52; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaultState {
    pub senior_principal: i64,
    pub junior_principal: i64,
    pub senior_shares: i64,
    pub junior_shares: i64,
    pub exposure: i64,
    pub qsen_cov: [u8; 32],
    pub qjun_cov: [u8; 32],
    pub unproven_open: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct VaultPolicy {
    pub floor_bps: i64,
    pub cap_bps: i64,
    pub tenor: i64,
    pub window: i64,
    pub pause_pct: i64,
    pub unproven_cap: i64,
}

pub const POLICY: VaultPolicy = VaultPolicy { floor_bps: 8000, cap_bps: 11540, tenor: 5, window: 2, pause_pct: 1000, unproven_cap: 100_000 };

pub fn deployer_key() -> secp256k1::Keypair {
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &[77; 32]).unwrap()
}

pub fn template_bytes(a: &SilAbiArtifact) -> (Vec<u8>, Vec<u8>) {
    let c = a.contracts.values().next().unwrap();
    let span = &c.compiled.state_span;
    let code = &c.compiled.bytecode;
    (code[..span.offset].to_vec(), code[span.offset + span.len..].to_vec())
}

pub fn any_terms() -> Terms {
    Terms { notional: 1, floor_hp: 1, cap_hp: 1, tenor: 1, window: 1, w0_dt: 0, w0_p_dt: 0, w0_hp_dt: 0, put_coll: 0, called_at: 0, called_side: 0, proven: 1 }
}

pub fn any_router() -> RouterState {
    RouterState { miner: [1; 32], bucket_start: 0, cur: 0, prev: 0, collar_cov: [0; 32] }
}

pub fn any_share() -> ShareState {
    ShareState { amount: 0, owner: [0; 32], scheme: 0 }
}

pub fn vault_args(s: &VaultState, p: &VaultPolicy) -> Vec<ArtifactValue> {
    let (acc_t, acc_p, acc_s) = template_parts(&acc_at(&START));
    let (col_t, col_p, col_s) = template_parts(&collar_at(&any_terms()));
    let (rt_t, rt_p, rt_s) = template_parts(&router_at(&any_router()));
    let (sh_t, sh_p, sh_s) = template_parts(&share_at(&any_share()));
    let b = |x: &[u8]| ArtifactValue::Bytes(x.to_vec());
    let i = ArtifactValue::Int;
    vec![
        b(&net().acc_cov), b(&acc_t), i(acc_p), i(acc_s),
        b(&col_t), i(col_p), i(col_s),
        b(&rt_t), i(rt_p), i(rt_s),
        b(&sh_t), i(sh_p), i(sh_s),
        b(&net().deployer.unwrap_or_else(|| deployer_key().x_only_public_key().0.serialize())), i(p.unproven_cap),
        i(p.floor_bps), i(p.cap_bps), i(p.tenor), i(p.window), i(p.pause_pct),
        i(s.senior_principal), i(s.junior_principal), i(s.senior_shares), i(s.junior_shares), i(s.exposure),
        b(&s.qsen_cov), b(&s.qjun_cov), i(s.unproven_open),
    ]
}

pub fn vault_real(s: &VaultState, p: &VaultPolicy) -> SilAbiArtifact {
    compile(VAULT_SOURCE, &vault_args(s, p))
}

pub fn navs(s: &VaultState, assets: i64) -> (i64, i64) {
    let principal = s.senior_principal + s.junior_principal;
    let sv = if assets >= principal {
        s.senior_principal + (assets - principal) * 3000 / 10000
    } else {
        let jv = (s.junior_principal - (principal - assets)).max(0);
        assets - jv
    };
    (sv, assets - sv)
}

pub fn mul_div(a: i64, b: i64, d: i64) -> i64 {
    (a / 100_000) * (b / 100_000) / (d / 100_000) * 100_000
}

pub struct RouterUtxo {
    pub cov: Hash,
    pub outpoint: TransactionOutpoint,
    pub state: RouterState,
    pub value: u64,
    pub genesis: (TransactionOutpoint, u32, u64),
}

pub fn router_utxo_entry(r: &RouterUtxo) -> UtxoEntry {
    UtxoEntry::new(r.value, script_public_key_of(&router_at(&r.state)), 0, false, Some(r.cov))
}

pub fn router_output(s: &RouterState, value: u64, auth: u16, cov: Hash) -> TransactionOutput {
    TransactionOutput::with_covenant(value, script_public_key_of(&router_at(s)), Some(CovenantBinding::new(auth, cov)))
}

pub async fn create_router(e: &mut Env, miner: [u8; 32]) -> RouterUtxo {
    create_router_with_state(e, RouterState { miner, bucket_start: 0, cur: 0, prev: 0, collar_cov: [0; 32] }).await
}

pub async fn create_router_with_state(e: &mut Env, state: RouterState) -> RouterUtxo {
    use kaspa_consensus_core::hashing::covenant_id::covenant_id;
    let value = 1_000_000_000u64;
    let mut out = TransactionOutput::new(value, script_public_key_of(&router_at(&state)));
    let genesis_outpoint = e.funder;
    let cov = covenant_id(genesis_outpoint, std::iter::once((0u32, &out)));
    out.covenant = Some(CovenantBinding::new(0, cov));
    let change = TransactionOutput::new(e.funder_value - value, anyone());
    let tx = build(vec![(e.funder, vec![], 1)], vec![UtxoEntry::new(e.funder_value, anyone(), 0, false, None)], vec![out, change]);
    e.mempool(&tx).expect("création du routeur");
    e.mine(vec![tx.clone()]).await.unwrap();
    e.funder = TransactionOutpoint::new(tx.id(), 1);
    e.funder_value -= value;
    RouterUtxo { cov, outpoint: TransactionOutpoint::new(tx.id(), 0), state, value, genesis: (genesis_outpoint, 0, value) }
}

pub async fn feed_router(e: &mut Env, r: &mut RouterUtxo, blocks: usize) {
    let inbox = script_public_key_of(&inbox_at(r.cov.as_bytes()));
    for _ in 0..blocks {
        e.mine_paying(&inbox).await;
    }
    e.mine_paying(&anyone()).await;
    e.mine_paying(&anyone()).await;
    let cbs = e.coinbase_outputs_to(&inbox, &[]);
    let sum: i64 = cbs.iter().map(|(_, en)| en.amount as i64).sum();
    let daa = cbs.iter().map(|(_, en)| en.block_daa_score as i64).max().unwrap();
    let next = router_collect_next(&r.state, sum, daa);
    let args = vec![ArtifactValue::Int(1), ArtifactValue::Int(cbs.len() as i64), ArtifactValue::Int(0), ArtifactValue::Int(1)];
    let mut inputs = vec![(r.outpoint, spk_with_redeem(&router_at(&r.state), "collect", &args), 100u16)];
    let mut entries = vec![router_utxo_entry(r)];
    for (o, en) in &cbs {
        inputs.push((*o, spk_with_redeem(&inbox_at(r.cov.as_bytes()), "sweep", &[]), 10));
        entries.push(en.clone());
    }
    let outputs = vec![router_output(&next, r.value, 0, r.cov), miner_output(sum as u64 - 100_000)];
    let tx = build(inputs, entries, outputs);
    e.mempool(&tx).expect("collecte");
    e.mine(vec![tx.clone()]).await.unwrap();
    r.outpoint = TransactionOutpoint::new(tx.id(), 0);
    r.state = next;
}

#[derive(serde::Deserialize, Debug, Clone)]
pub struct Attack {
    pub id: String,
    pub target: String,
    pub operator: String,
    pub field: String,
    pub delta: i64,
    pub delta2: i64,
    pub invariant: String,
}

pub fn red_team(target: &str) -> Vec<Attack> {
    #[derive(serde::Deserialize)]
    struct File {
        attacks: Vec<Attack>,
    }
    let f: File = serde_json::from_str(include_str!("red_team/attacks.json")).unwrap();
    f.attacks.into_iter().filter(|a| a.target == target).collect()
}

pub fn acc_field<'a>(s: &'a mut AccState, field: &str) -> &'a mut i64 {
    match field {
        "ts" => &mut s.ts,
        "work" => &mut s.work,
        "blue_score" => &mut s.blue_score,
        "sum_dt" => &mut s.sum_dt,
        "sum_h_dt" => &mut s.sum_h_dt,
        "last_h" => &mut s.last_h,
        "sum_p_dt" => &mut s.sum_p_dt,
        "sum_hp_dt" => &mut s.sum_hp_dt,
        "last_price" => &mut s.last_price,
        "cp_ts" => &mut s.cp_ts,
        "cp_work" => &mut s.cp_work,
        "rate_cur" => &mut s.rate_cur,
        "rate_prev" => &mut s.rate_prev,
        _ => &mut s.last_price_end,
    }
}

pub fn term_field<'a>(t: &'a mut Terms, field: &str) -> &'a mut i64 {
    match field {
        "notional" => &mut t.notional,
        "floor_hp" => &mut t.floor_hp,
        "cap_hp" => &mut t.cap_hp,
        "tenor" => &mut t.tenor,
        "window" => &mut t.window,
        "w0_dt" => &mut t.w0_dt,
        "w0_p_dt" => &mut t.w0_p_dt,
        "w0_hp_dt" => &mut t.w0_hp_dt,
        "put_coll" => &mut t.put_coll,
        "called_at" => &mut t.called_at,
        "called_side" => &mut t.called_side,
        _ => &mut t.proven,
    }
}
