use kaspa_hashes::Hash;
use kaspa_rpc_core::api::rpc::RpcApi;
use kaspa_seq_commit::hashing::{lane_key, smt_leaf_hash, COINBASE_LANE_KEY};
use kaspa_seq_commit::types::SmtLeafInput;
use quorum_tx::client::Tn10;
use quorum_tx::witness::{ChainBlock, MergedBlock};

pub async fn pick_chain_block(tn: &Tn10, behind: u64) -> Result<Hash, String> {
    let dag = tn.rpc.get_block_dag_info().await.map_err(|e| e.to_string())?;
    let mut hash = dag.sink;
    for _ in 0..behind {
        let b = tn.rpc.get_block(hash, false).await.map_err(|e| e.to_string())?;
        hash = b.verbose_data.ok_or("pas de données verbeuses")?.selected_parent_hash;
    }
    Ok(hash)
}

async fn merged(tn: &Tn10, hash: Hash) -> Result<(MergedBlock, u64), String> {
    let b = tn.rpc.get_block(hash, true).await.map_err(|e| e.to_string())?;
    let cb = b.transactions.first().ok_or("pas de coinbase")?;
    Ok((
        MergedBlock { hash, blue_work_be: b.header.blue_work.to_be_bytes(), coinbase_payload: cb.payload.clone() },
        b.header.blue_work.as_u64(),
    ))
}

pub async fn chain_block(tn: &Tn10, hash: Hash) -> Result<ChainBlock, String> {
    let x = tn.rpc.get_block(hash, false).await.map_err(|e| e.to_string())?;
    let v = x.verbose_data.clone().ok_or("pas de données verbeuses")?;
    let parent = v.selected_parent_hash;
    let parent_header = tn.rpc.get_block(parent, false).await.map_err(|e| e.to_string())?.header;
    let mut others: Vec<(u64, Hash)> = Vec::new();
    for h in v.merge_set_blues_hashes.iter().chain(v.merge_set_reds_hashes.iter()) {
        if *h != parent {
            let (_, bw) = merged(tn, *h).await?;
            others.push((bw, *h));
        }
    }
    others.sort();
    let mut mergeset = vec![merged(tn, parent).await?.0];
    for (_, h) in others {
        mergeset.push(merged(tn, h).await?.0);
    }
    let proof = tn
        .rpc
        .get_seq_commit_lane_proof(hash, COINBASE_LANE_KEY)
        .await
        .map_err(|e| e.to_string())?;
    let smt = kaspa_smt::proof::OwnedSmtProof::from_bytes(&proof.smt_proof).map_err(|e| e.to_string())?;
    let leaf = proof.lane.as_ref().map(|l| smt_leaf_hash(&SmtLeafInput { lane_tip: &l.tip, blue_score: l.blue_score }));
    let lanes_root = smt
        .compute_root::<kaspa_hashes::SeqCommitActiveNode>(&COINBASE_LANE_KEY, leaf)
        .map_err(|e| e.to_string())?;
    let _ = lane_key;
    Ok(ChainBlock {
        hash,
        parent_commit: proof.parent_seq_commit,
        inactivity_shortcut: proof.inactivity_shortcut,
        lanes_root,
        parent_timestamp: parent_header.timestamp,
        daa_score: x.header.daa_score,
        blue_score: x.header.blue_score,
        mergeset,
    })
}
