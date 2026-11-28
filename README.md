# Quorum

A one-month income collar for Kaspa miners, built for the "Build AI on Kaspa" hackathon (28 Nov 2026).
The part built and tested today is the trust-minimised core: a covenant accumulator that reads the network hashrate and the block subsidy from Kaspa consensus itself (KIP-21 sequencing commitment), plus a signed price feed.

## Honesty about what was built when

- The research and the product design (collar, risk model, backtests) were prepared before the event, as notes kept outside this repository.
- **All code in this repository was written during the hackathon**, in commits after 10:30 on 28 Nov. No code, test or data file was copied from the earlier notes. Market data was re-downloaded today.
- Silverscript v1.0.2 and the kaspa 2.1.0 crates are used as libraries.

## The idea

A miner is paid in KAS. Its income depends on the KAS price and on how much hashrate competes for the same block rewards. In 3.7 years of history its worst month fell to 59 % of a normal month. The collar keeps a month's income between 80 % and about 113 % of a base that follows emission (60 % floor during an ASIC wave), settled in KAS on the 30-day average.

The hashrate side of that contract must not depend on anyone's word, so it is read on-chain. That is what the accumulator does.

## What is built

### 1. Accumulator covenant (`contracts/accumulator.sil`, Silverscript)
On each refresh the contract:
1. calls `OpChainblockSeqCommit(block)` for a chain block (consensus refuses blocks older than the finality window);
2. rebuilds that commitment from a witness: a miner-payload leaf (merged block hash, `blue_work`, coinbase payload), a Merkle path, the mergeset context (parent timestamp, DAA score, blue score), the activity root and the parent commitment, all with keyed BLAKE3 as in KIP-21;
3. reads the subsidy from the coinbase payload and the cumulative work from `blue_work`;
4. computes `H = subsidy × Δt × K / Δwork` (KAS earned per hashrate unit and day), and accumulates `Σ H·Δt`, `Σ price·Δt`, `Σ price·H·Δt` in its own state, so a missed refresh loses detail but not the average;
5. verifies a signed price (QRM1 envelope, one signer behind a `PriceFeed` interface) and a circuit breaker that refuses a price jump above 20 % between refreshes;
6. forces the next state into the continuation output and refuses to leak funds.

The witness builder (`crates/quorum-tx/src/witness.rs`) recomputes the exact consensus commitment. On TestConsensus it matches the block headers, and on TN10 it matched the real commitments, including blocks with a 4-block mergeset (Merkle path of depth 2).

### 2. Tests in real consensus (`tests/accumulator.rs`)
Every case is validated by the node mempool path and then inside a block (TestConsensus).
- Accepted: honest refreshes, state following the chain, a block proven through a Merkle path of depth 1 (both leaves).
- Refused: forged `blue_work`; forged subsidy; invented merged block; forged timestamp; inflated `H` in the next state; inflated `ΣH·Δt`; one sompi diverted; a refresh older than the state; a block older than the finality window (`BlockIsTooDeep`); a price signed by another key; a price different from the signed one; a stale signed price; a 30 % price jump (circuit breaker).
- The QRM1 vector produced by the Python signer is read identically by the Rust test (same digest, valid BIP340 signature).

Run: `cargo test --release -p quorum-tests --test accumulator`

### 3. Price agent and signed feed (`agents/`, Python, 29 tests)
- `data.py`: re-downloads KAS/USDT daily closes (Gate.io) and the network hashrate (api.kaspa.org).
- `pricing.py`: computes `H` from emission and hashrate (matches the node's 1.9445 KAS block reward to 0.5 %), the regime (ASIC wave if hashrate +25 % in 30 days), and the cap that gives the vault a 1 %/month expected gain. The cap is computed on the history and on a jump-diffusion model, and **the lowest of the two is published**. Losses are counted in KAS at the average settlement price. On 27 Nov: floor 80 %, cap 115.6 % (history) vs 126.6 % (model); the put never needed more than 0.29 × H of collateral in history.
- `qrm1.py`, `bip340.py`: our oracle envelope `QRM1` (not to be confused with the official KCC-1 standard) and a pure-Python BIP340 checked against the official test vector.
- `oracle_service.py`: the single signed price source, with a median over three venues, a refusal on divergence, and the jump circuit breaker.

### 4. TN10 (`crates/quorum-tx`, `crates/quorum-keeper`)
A Rust transaction layer over wRPC (network id checked before every send, mainnet addresses refused, every transaction logged to `out/testnet_txids.json`), a covenant deployer and a keeper that builds the witness from node RPC and refreshes the accumulator.

Transactions (explorer links are in `out/testnet_txids.json`):
- first anchor: `7a9bab2a4c3e8be907da715c8019aaa7c9cbc0714aa9b5e3f211dd4f623f3255`
- accumulator covenant (TN10 parameters), created: [`d38e730e…`](https://explorer-tn10.kaspa.org/txs/d38e730e4f0961fed20f9317d0913dd60c1214ceb89b8e8fc664ffc009539d02)
- first refresh, bootstraps the state from a real chain block: [`3b005896…`](https://explorer-tn10.kaspa.org/txs/3b00589659cff04360fbceb0a2be36b1bfb3bfe75d2162d26fc568600fba5af1)
- second refresh, 93 s later: the script derives H from the consensus work and subsidy, and accumulates price and price·H: [`026a9ec2…`](https://explorer-tn10.kaspa.org/txs/026a9ec2a76e294a98c7c1efca44e00c4b3111a51e48628166d2b774f3121e71)
  (state read back: Δt = 93 s, `last_h` = 8 485 260 576 sompi per 1 kH/s-day, implied TN10 hashrate about 28 MH/s)

Earlier covenant deployments in that file (four, before the last) were abandoned. The first used a mainnet scaling constant that gives 0 on TN10, whose `blue_work` is tiny; the next two used units too coarse for TN10's roughly 35 MH/s. The TN10 contract is parameterised at construction (`loBytes`, `msPerUnit`, `k100`). Mainnet values would be `loBytes=7`, 100 TH/s unit, `k100=119904`.

## Decisions and limits

- Single price source (jury decision at 14:00): the 5-of-7 oracle quorum, the bond, the second quorum and the oracle fees are out of scope. See `docs/DECISIONS.md`.
- The accumulator reads the hashrate of the network it runs on. TN10's hashrate is not Kaspa mainnet's.
- Not built today: the collar contracts (put and call on the accumulator), the senior/junior vault, the coinbase router, the advisor and supervisor agents, the paid MCP server. The risk model and the backtests exist as design notes and as the price agent above.
- Data: one ASIC wave in the history; the 5 % cost of hashrate rental used in the manipulation analysis is an assumption.
- The AI never holds a key and never spends. Nothing in this repository gives an agent signing authority.

## A risk specific to Quorum

Our miners would vote the price (in the KSD design) and also buy protection, so they would be tempted to bias it downwards. The bias is bounded by the median (limited to the gap between honest venues), by our 30-day average, and by sizing each collar to at most 0.9 × the miner's proven production over 14 days. None of this is tested yet.

## Roadmap

1. Replace our single price source with the ecosystem price feed, without changing the contracts. The `PriceFeed` interface should later be able to read the price from coinbase payloads: Kaspa Dollar (KSD) is designed to take its price from miner votes in coinbases (tag KVOT, median over 6 000 blocks, 25 % per hour limit, ZK proof checked against `OpChainblockSeqCommit`), with a launch planned for September 2027 if its funding succeeds. This comes from its whitepaper v1.1 as read by the team and is not verified by us; whether other applications may read that price has to be confirmed with its author.
2. Settle in dollars through an on-chain stablecoin: kUSDT (Trestly) has been live on Kaspa mainnet since 15 Nov 2026 (KCC-20, backed by USDT locked on Ethereum and BNB, so it trusts a bridge), and KSD is expected in 2027. A dollar minted against KAS is most fragile during a KAS crash, exactly when miners must be paid, so aim for the most robust stablecoin, possibly backed by external assets (PAXG model).
3. ZK: prove miners' past production beyond the roughly 30-hour node window (archive node and Groth16 proof), which removes pool attestations; and bootstrap the accumulator with 30 days of history without trust.
4. A community-funded reserve: contributors buy qJUN tokens and become the junior tranche, rather than donating, within a compliant legal framework.
5. Then: option series as KCC-20 tokens for a secondary market, a third pool if demand justifies it (daily settlement, or in dollars), and independent price operators if the ecosystem does not provide one.

## Layout

```
contracts/    accumulator.sil
crates/       quorum-tx (wRPC, witness builder), quorum-keeper (deploy, refresh)
tests/        TestConsensus tests for the accumulator
agents/       data, price agent, QRM1, signed price source (pytest)
interfaces/   QRM1 reference vector
data/         market data downloaded on 28 Nov
docs/         DECISIONS.md, one dated line per decision
```
