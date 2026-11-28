use quorum_tests::{AccState, Terms, VaultState};
use serde::{Deserialize, Serialize};

pub const PATH: &str = "out/tn10_deployment.json";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Utxo {
    pub txid: String,
    pub index: u32,
    pub value: u64,
    pub cov: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Deployment {
    pub acc: Option<Utxo>,
    pub acc_state: Option<Vec<i64>>,
    pub vault: Option<Utxo>,
    pub vault_state: Option<(i64, i64, i64, i64, i64, String, String, i64)>,
    pub sen_reserve: Option<(Utxo, i64)>,
    pub jun_reserve: Option<(Utxo, i64)>,
    pub collar: Option<Utxo>,
    pub collar_terms: Option<[i64; 12]>,
}

pub fn load() -> Deployment {
    std::fs::read_to_string(PATH).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save(d: &Deployment) {
    std::fs::create_dir_all("out").unwrap();
    std::fs::write(PATH, serde_json::to_string_pretty(d).unwrap()).unwrap();
}

pub fn acc_to(s: &AccState) -> Vec<i64> {
    vec![s.ts, s.work, s.blue_score, s.sum_dt, s.sum_h_dt, s.last_h, s.sum_p_dt, s.sum_hp_dt, s.last_price, s.cp_ts, s.cp_work, s.rate_cur, s.rate_prev, s.last_price_end]
}

pub fn acc_from(a: &[i64]) -> AccState {
    AccState {
        ts: a[0],
        work: a[1],
        blue_score: a[2],
        sum_dt: a[3],
        sum_h_dt: a[4],
        last_h: a[5],
        sum_p_dt: a[6],
        sum_hp_dt: a[7],
        last_price: a[8],
        cp_ts: a[9],
        cp_work: a[10],
        rate_cur: a[11],
        rate_prev: a[12],
        last_price_end: a.get(13).copied().unwrap_or(0),
    }
}

pub fn vault_to(s: &VaultState) -> (i64, i64, i64, i64, i64, String, String, i64) {
    (s.senior_principal, s.junior_principal, s.senior_shares, s.junior_shares, s.exposure, hex::encode(s.qsen_cov), hex::encode(s.qjun_cov), s.unproven_open)
}

pub fn vault_from(v: &(i64, i64, i64, i64, i64, String, String, i64)) -> VaultState {
    let b = |h: &str| -> [u8; 32] { hex::decode(h).unwrap().try_into().unwrap() };
    VaultState {
        senior_principal: v.0,
        junior_principal: v.1,
        senior_shares: v.2,
        junior_shares: v.3,
        exposure: v.4,
        qsen_cov: b(&v.5),
        qjun_cov: b(&v.6),
        unproven_open: v.7,
    }
}

pub fn terms_to(t: &Terms) -> [i64; 12] {
    [t.notional, t.floor_hp, t.cap_hp, t.tenor, t.window, t.w0_dt, t.w0_p_dt, t.w0_hp_dt, t.put_coll, t.called_at, t.called_side, t.proven]
}

pub fn terms_from(a: &[i64; 12]) -> Terms {
    Terms {
        notional: a[0],
        floor_hp: a[1],
        cap_hp: a[2],
        tenor: a[3],
        window: a[4],
        w0_dt: a[5],
        w0_p_dt: a[6],
        w0_hp_dt: a[7],
        put_coll: a[8],
        called_at: a[9],
        called_side: a[10],
        proven: a[11],
    }
}
