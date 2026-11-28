use kaspa_hashes::{Hash, ZERO_HASH};
use kaspa_seq_commit::hashing::{
    activity_root_hash, mergeset_context_hash, miner_payload_leaf, miner_payload_root, payload_and_context_digest,
    seq_commit, seq_state_root,
};
use kaspa_seq_commit::types::{MergesetContext, MinerPayloadLeafInput, SeqCommitInput, SeqState};

pub const WORK_LO_BYTES_NETWORK: usize = 7;

#[derive(Clone)]
pub struct MergedBlock {
    pub hash: Hash,
    pub blue_work_be: [u8; 24],
    pub coinbase_payload: Vec<u8>,
}

#[derive(Clone)]
pub struct ChainBlock {
    pub hash: Hash,
    pub parent_commit: Hash,
    pub inactivity_shortcut: Hash,
    pub lanes_root: Hash,
    pub parent_timestamp: u64,
    pub daa_score: u64,
    pub blue_score: u64,
    pub mergeset: Vec<MergedBlock>,
}

#[derive(Clone, Debug)]
pub struct Witness {
    pub block_hash: Hash,
    pub parent_commit: Hash,
    pub activity_root: Hash,
    pub ts: u64,
    pub daa: u64,
    pub blue_score: u64,
    pub merged_hash: Hash,
    pub work_hi: Vec<u8>,
    pub work_lo: Vec<u8>,
    pub payload: Vec<u8>,
    pub path: Vec<u8>,
    pub depth: u64,
    pub expected_commit: Hash,
}

pub fn consensus_order(selected_parent: MergedBlock, mut others: Vec<MergedBlock>) -> Vec<MergedBlock> {
    others.sort_by(|a, b| a.blue_work_be.cmp(&b.blue_work_be).then_with(|| a.hash.cmp(&b.hash)));
    let mut out = vec![selected_parent];
    out.extend(others);
    out
}

fn leaf_of(b: &MergedBlock) -> Hash {
    miner_payload_leaf(MinerPayloadLeafInput { block_hash: &b.hash, blue_work_be_bytes: &b.blue_work_be, payload: &b.coinbase_payload })
}

pub fn merkle_path(leaves: &[Hash], index: usize) -> Vec<(Hash, bool)> {
    let mut path = Vec::new();
    if leaves.len() <= 1 {
        return path;
    }
    let mut level: Vec<Option<Hash>> = leaves.iter().copied().map(Some).collect();
    let mut idx = index;
    while level.len() > 1 {
        let next_len = level.len().next_power_of_two();
        level.resize(next_len, None);
        let sibling_idx = idx ^ 1;
        let sibling = level[sibling_idx].unwrap_or(ZERO_HASH);
        path.push((sibling, sibling_idx < idx));
        level = level
            .chunks(2)
            .map(|p| match p[0] {
                None => None,
                Some(l) => Some(branch(l, p[1].unwrap_or(ZERO_HASH))),
            })
            .collect();
        idx /= 2;
    }
    path
}

fn branch(l: Hash, r: Hash) -> Hash {
    kaspa_merkle::merkle_hash_with_hasher(l, r, kaspa_hashes::SeqCommitMerkleBranch::default())
}

pub fn build(block: &ChainBlock, leaf_index: usize, lo_bytes: usize) -> Witness {
    let leaves: Vec<Hash> = block.mergeset.iter().map(leaf_of).collect();
    let payload_root = miner_payload_root(leaves.iter().copied());
    let ctx = mergeset_context_hash(&MergesetContext {
        timestamp: block.parent_timestamp,
        daa_score: block.daa_score,
        blue_score: block.blue_score,
    });
    let pd = payload_and_context_digest(&ctx, &payload_root);
    let activity_root = activity_root_hash(&block.inactivity_shortcut, &block.lanes_root);
    let state_root = seq_state_root(&SeqState { activity_root: &activity_root, payload_and_ctx_digest: &pd });
    let expected_commit = seq_commit(&SeqCommitInput { parent_seq_commit: &block.parent_commit, state_root: &state_root });

    let merged = &block.mergeset[leaf_index];
    let start = merged.blue_work_be.iter().position(|b| *b != 0).unwrap_or(24);
    let stripped = &merged.blue_work_be[start..];
    let split = stripped.len().saturating_sub(lo_bytes);
    let path = merkle_path(&leaves, leaf_index);
    let mut path_bytes = Vec::new();
    for (sibling, sibling_is_left) in &path {
        path_bytes.extend_from_slice(&sibling.as_bytes());
        path_bytes.push(u8::from(*sibling_is_left));
    }
    Witness {
        block_hash: block.hash,
        parent_commit: block.parent_commit,
        activity_root,
        ts: block.parent_timestamp,
        daa: block.daa_score,
        blue_score: block.blue_score,
        merged_hash: merged.hash,
        work_hi: stripped[..split].to_vec(),
        work_lo: stripped[split..].to_vec(),
        payload: merged.coinbase_payload.clone(),
        path: path_bytes,
        depth: path.len() as u64,
        expected_commit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(b: u8) -> Hash {
        Hash::from_bytes([b; 32])
    }

    fn fold(leaf: Hash, path: &[(Hash, bool)]) -> Hash {
        path.iter().fold(leaf, |n, (s, left)| if *left { branch(*s, n) } else { branch(n, *s) })
    }

    fn block(id: u8, work: u128) -> MergedBlock {
        let mut be = [0u8; 24];
        be[8..].copy_from_slice(&work.to_be_bytes());
        MergedBlock { hash: h(id), blue_work_be: be, coinbase_payload: vec![] }
    }

    #[test]
    fn mergeset_is_ordered_on_the_full_192_bit_blue_work() {
        let big = block(1, (1u128 << 86) + 5);
        let small = block(2, (1u128 << 85) + 9);
        assert!((big.blue_work_be[16..] < small.blue_work_be[16..]), "les 64 bits de poids faible donneraient l'ordre inverse");
        let order = consensus_order(block(9, 0), vec![big.clone(), small.clone()]);
        assert_eq!(order.iter().map(|b| b.hash).collect::<Vec<_>>(), vec![h(9), small.hash, big.hash]);
    }

    #[test]
    fn merkle_paths_rebuild_the_root_for_every_leaf_and_size() {
        for n in 1..=9usize {
            let leaves: Vec<Hash> = (0..n as u8).map(h).collect();
            let root = miner_payload_root(leaves.iter().copied());
            for i in 0..n {
                assert_eq!(fold(leaves[i], &merkle_path(&leaves, i)), root, "n={n} i={i}");
            }
        }
    }
}
