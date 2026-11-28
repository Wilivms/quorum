# Quorum

A one-month income collar for Kaspa miners, built for the "Build AI on Kaspa" hackathon (28 Nov 2026).
The part built and tested today is the trust-minimised core: a covenant accumulator that reads the network hashrate and the block subsidy from Kaspa consensus itself (KIP-21 sequencing commitment), plus a signed price feed.

## Honesty about what was built when

- The research and the product design (collar, risk model, backtests) were prepared before the event, as notes kept outside this repository.
- **All code in this repository was written during the hackathon**, in commits after 10:30 on 28 Nov. No code, test or data file was copied from the earlier notes. Market data was re-downloaded today.
- Silverscript v1.0.2 and the kaspa 2.1.0 crates are used as libraries.

## The idea

A miner is paid in KAS. Its income depends on the KAS price and on how much hashrate competes for the same block rewards. Over the 1 317 overlapping 30-day windows from March 2023 to November 2026, the worst month fell to 58 % of its base in calm periods and to 35 % during the 2023 ASIC wave (`agents/pricing.py`, `miner_stats`). The collar keeps a month's income between 80 % and 115.4 % of a base that follows emission (floor 60 % during an ASIC wave), settled in KAS on the 30-day average. On the same history it costs the miner 0.62 % of revenue in calm periods (0.77 % in a wave).

The hashrate side of that contract must not depend on anyone's word, so it is read on-chain. That is what the accumulator does.

## What is built

### 1. Accumulator covenant (`contracts/accumulator.sil`, Silverscript)
On each refresh the contract:
1. calls `OpChainblockSeqCommit(block)` for a chain block (consensus refuses blocks older than the finality window);
2. rebuilds that commitment from a witness: the miner-payload leaf of the block's **selected parent** (leaf 0 of the mergeset, enforced by the Merkle path), its `blue_work` and coinbase payload, the mergeset context (selected parent timestamp, DAA score, blue score), the activity root and the parent commitment, all with keyed BLAKE3 as in KIP-21. Using the selected parent pairs its `blue_work` with its own timestamp;
3. reads the subsidy from the coinbase payload and the cumulative work from `blue_work`, without its `loBytes` low bytes;
4. computes `H = (subsidy × k100 / 100) × Δt / Δwork` (KAS earned per hashrate unit and day), and accumulates `Σ H·Δt`, `Σ price·Δt`, `Σ price·H·Δt` in its own state, so a missed refresh loses detail but not the average;
5. verifies a signed price (QRM1 envelope, one signer behind a `PriceFeed` interface) and a circuit breaker: at most 20 % per `jumpWindow` (one hour on TN10), so a lasting move goes through after enough time instead of locking the accumulator;
6. requires exactly one continuation output, at index 0, bound to the same covenant and carrying the next state, with at least the input value: the covenant never pays fees (the keeper pays them from its own input).

The witness builder (`crates/quorum-tx/src/witness.rs`) recomputes the exact consensus commitment. On TestConsensus it matches the block headers, and on TN10 it matched the real commitments, including blocks with a 4-block mergeset (Merkle path of depth 2).

### 2. Tests in real consensus (`tests/accumulator.rs`)
Every case is validated by the node mempool path and then inside a block (TestConsensus).
- Accepted: honest refreshes, state following the chain, the selected parent proven through a Merkle path of depth 1, a refresh after a long interval (no overflow), a lasting 30 % price move after several breaker windows.
- Refused: forged `blue_work`; forged subsidy; invented merged block; a mergeset leaf other than the selected parent; forged timestamp; inflated `H` in the next state; inflated `ΣH·Δt`; one sompi taken from the covenant; a second covenant output with a forged state; a continuation without the covenant binding; a refresh older than the state; a block older than the finality window (`BlockIsTooDeep`); a price signed by another key; a price different from the signed one; a stale signed price; a 30 % price jump within one breaker window.
- 2 068 hostile mutants of an honest refresh (every byte of the signature script and of the output script, and the output value): none accepted.
- The QRM1 vector produced by the Python signer is read identically by the Rust test (same digest, valid BIP340 signature).
- 13 tests in `tests/accumulator.rs`, 5 unit tests in `quorum-tx` (network guard, Merkle paths, mergeset order on 192 bits, committed storage mass).

Run: `cargo test --release -p quorum-tests --test accumulator`

### 3. Collar covenant (`contracts/collar.sil`)
One covenant per miner position holds both legs: the vault's put collateral and the miner's call collateral.
- **Own average.** At writing, the collar records the accumulator sums `Σ dt`, `Σ price·dt`, `Σ price·H·dt`. Its average hashprice and price are taken over its own period only, so a late entrant cannot buy into a month whose average is already known.
- **Expiry.** The collar can be settled once the accumulator has covered `tenor` units since the writing (30 days on the network).
- **Settlement without the loser's signature.** Anyone can call `settle`. The script reads the accumulator (pinned by covenant ID and template hash), computes `put = notional × (floor − avgHp) / avgPrice` and `call = notional × (avgHp − cap) / avgPrice` in KAS, caps each at its collateral, pays the miner by P2PK and returns the rest to the vault covenant, and ends the covenant.
- **Margin call on the running average.** The due is estimated as `(elapsed × running average + remaining × spot) / tenor`. If either side's estimated due exceeds its collateral, anyone can call it. The called side has `window` units to top up. After the window, `liquidate` settles early on the estimate. `clear` lifts the call once the collateral covers the estimate again.

Tests (`tests/collar.rs`, 9 tests, TestConsensus): put paid to the miner, call paid to the vault, collateral returned inside the collar. Refused: settlement before expiry; one sompi too many to the miner or the vault, or kept by the keeper; a collar recreated at settlement; an accumulator from another covenant; a margin call on a covered side; liquidation inside the window or after a top-up; lifting a call without a top-up. Two collars written at different times settle on their own periods, and B cannot be settled on A's numbers. A day-by-day sweep shows settlement refused on days 1 to 29 and accepted from day 30. 121 hostile mutants of an honest settlement are all refused.

### 4. Vault in two tranches, KCC-20-style shares, coinbase router

**Vault (`contracts/vault.sil`).** A single covenant holds the free KAS, and its state tracks senior and junior principal, the share supply of each tranche, and the exposure (put collateral locked in open collars).
- **Waterfall.** If the vault has gained, the senior keeps its principal plus 30 % of the gain and the junior takes the rest. If it has lost, the junior absorbs the loss first and the senior is repaid at par until the junior is wiped out.
- **Ratio checks.** Every new risk (writing a collar) checks exposure ≤ 25 % of assets and junior ≥ 25 % of assets. A senior deposit checks the junior ratio, a senior withdrawal the exposure ratio, and a junior withdrawal both. Settlements and junior top-ups are never blocked, so a loss cannot lock the vault.
- **`deposit`.** Releases shares from the tranche's reserve token at NAV.
- **`withdraw`.** Takes the holder's shares back into the reserve and pays NAV to the holder's key. The holder signs the token move; the vault only checks the amounts.
- **`write`.** Builds the collar from the accumulator, never from the caller:
  - floor and cap come from the policy applied to the spot hashprice times 2^(−0.5/12);
  - put collateral is 0.6 × N × H and call collateral at least 0.4 × N × H;
  - the write snapshot is the accumulator's sums;
  - new writes pause when the accumulator's work rate over the last checkpoint period exceeds the previous one by more than `pausePct` (15 %);
  - the size is capped at 0.9 × the router's proven production, scaled from 14 days to the month;
  - a miner without a router can write within a shared budget (`unprovenCap`, in unit-days, meant as 1 % of the network); the collar records whether it is proven, and settlement frees the budget.
- **`init`.** Records the qSEN and qJUN token covenant IDs once, with the deployer's signature, from reserves owned by the vault. This breaks the cycle between the vault's covenant ID and its tokens' IDs.
- **`receive`.** Releases the exposure of a settled collar that names this vault.

**Shares (`contracts/share.sil`).** qSEN and qJUN are token covenants with the KCC-20 state layout (`amount, owner, owner_scheme, borrow_scheme, borrow_guard, extension_commitment`) and the KCC-1 leader/delegator transfer, with conservation of amounts. Supported owner schemes are `p2pk-schnorr/v1` and `covenant-id/v1`; borrowing is disabled. That is a subset of KCC-20, not a conformant implementation (the standard requires the three borrow schemes). Each tranche's reserve is owned by the vault's covenant ID, so only a transaction that spends the vault can move it.

**Coinbase router (`contracts/router.sil`, `contracts/inbox.sil`).** The miner points its coinbase at an inbox script that can only be spent together with its router.
- `collect` counts only inputs for which `OpTxInputIsCoinbase` is true and that pay that inbox. It keeps the production of two buckets of `bucketDaa` DAA, pays the miner, and sends 20 % to the bound collar's call collateral.
- `bind` needs the miner's signature.
- The vault checks the router's lineage. It recomputes the router's KIP-20 covenant ID from a genesis output whose state has zero production, so a router created with forged production is refused.

Tests (TestConsensus):
- Vault, 10 tests:
  - shares at NAV, with one extra share refused;
  - a senior deposit that would push the junior under 25 % refused, junior deposit accepted;
  - redemption at NAV, with one sompi more or another payee refused;
  - writing within limits, with exposure above 25 %, a floor off by one, forged write sums or call collateral under 0.4 × H refused;
  - size capped by proven production;
  - pause;
  - settlement releasing the exposure, and refused if it does not;
  - junior absorbs a loss while the senior redeems at par;
  - router with forged production refused;
  - unproven miners: above the budget, or claiming proof without a router, refused;
  - `init` refused without the deployer's signature, with a reserve the vault does not own, or a second time.
- Shares, 3 tests: signed transfer; unsigned transfer, wrong signer, inflation, unsupported owner scheme, delegator without signature and reserve spent without the vault all refused; reserve release with the vault; two-owner merge.
- Router, 3 tests: production counted from coinbases; inflated production, short miner payout, ordinary output counted as coinbase and inbox swept without the router all refused; 20 % routed to the bound collar, and one sompi less or no routing refused; binding without the miner's signature refused.

Limits:
- Collateral is counted at par in the NAV (no mark-to-market).
- `mulDiv` works in units of 10⁵ sompi, which bounds a pool to about 1 million KAS before an overflow refuses the transaction.
- A collar not written by the vault but naming it can still lower the recorded exposure, though only by donating the same amount to the vault.
- The unproven budget is a deployment constant computed off-chain, not read from the chain.
- The vault tests use `pausePct` = 1000 because TestConsensus timestamps jitter under load; the pause itself is tested with a negative threshold.

### 5. Price agent and signed feed (`agents/`, Python, 32 tests)
- `data.py`: re-downloads KAS/USDT daily closes (Gate.io) and the network hashrate (api.kaspa.org).
- `pricing.py`: computes `H` from emission and hashrate (matches the node's 1.9445 KAS block reward to 0.5 %), the regime (ASIC wave if hashrate +25 % in 30 days), and the cap that gives the vault a 1 %/month expected gain. The cap is computed on the history and on a jump-diffusion model, and **the lowest of the two is published**. Losses are counted in KAS at the average settlement price. On 27 Nov: floor 80 %, cap 115.4 % (history) vs 126.4 % (model). On the history the put never needed more than 0.28 × H of collateral in calm windows and 0.32 × H in wave windows, against 0.6 × H posted.
- `qrm1.py`, `bip340.py`: our oracle envelope `QRM1` (not to be confused with the official KCC-1 standard) and a pure-Python BIP340 checked against the official test vector.
- `oracle_service.py`: the single signed price source, with a median over three venues, a refusal on divergence, and the same circuit breaker as the contract (20 % per hour).

### 6. TN10 (`crates/quorum-tx`, `crates/quorum-keeper`)
A Rust transaction layer over wRPC (network id checked before every send, mainnet addresses refused, every transaction logged to `out/testnet_txids.json`), a covenant deployer and a keeper that builds the witness from node RPC and refreshes the accumulator.

Transactions (all in `out/testnet_txids.json`, each with its explorer link; abandoned ones carry a `note`):
- first anchor: [`7a9bab2a…`](https://explorer-tn10.kaspa.org/txs/7a9bab2a4c3e8be907da715c8019aaa7c9cbc0714aa9b5e3f211dd4f623f3255)
- keeper funded: [`481c0011…`](https://explorer-tn10.kaspa.org/txs/481c00118bb1602c06b310b8ff7e615d8260f1303f7334edd654dfe36785e111)
- accumulator covenant `1ae9045a…`, created: [`ea0cb388…`](https://explorer-tn10.kaspa.org/txs/ea0cb388f1f0fd7b5c304d87ee346e30282f67e423a2287136a10a45f8914c33)
- first refresh, bootstraps the state from a real chain block: [`e94d4ead…`](https://explorer-tn10.kaspa.org/txs/e94d4ead17623485ee580fc458380858b8e1190c5f38a098a146ac76b37719ce)
- second refresh, 49 s later: the script derives H from the consensus work and subsidy, and accumulates price and price·H: [`ca8e9e12…`](https://explorer-tn10.kaspa.org/txs/ca8e9e12757ec79df161070f19b7d2d57a81923db288961d63619bff1b8e7c68)
  (state: Δt = 49 s, `last_h` = 8 681 892 056 sompi per 1 kH/s-day, implied TN10 hashrate about 27 MH/s; the covenant keeps its 10 KAS, the keeper paid 0.1 KAS per refresh)

Five earlier covenant deployments in that file were abandoned, each with its reason in its `note`: mainnet scaling on TN10's tiny `blue_work`, units too coarse, the 5-of-7 version replaced by the single source, and the pre-review contract. The contract is parameterised at construction (`loBytes`, `msPerUnit`, `k100`, `jumpWindow`). TN10 uses `loBytes=2`, a 1 kH/s unit, `k100=1318359`. Mainnet would use `loBytes=7`, a 100 TH/s unit, `k100=119904`, which no TN10 transaction has exercised.

## Decisions and limits

- Single price source (jury decision at 14:00): the 5-of-7 oracle quorum, the bond, the second quorum and the oracle fees are out of scope. See `docs/DECISIONS.md`.
- The accumulator reads the hashrate of the network it runs on. TN10's hashrate is not Kaspa mainnet's.
- Not built yet: the collar, vault and router on TN10, the advisor and supervisor agents, the keyless MCP server, the demo. The risk model and the backtests exist as design notes and as the price agent above.
- Data: one ASIC wave in the history; the 5 % cost of hashrate rental used in the manipulation analysis is an assumption.
- The AI never holds a key and never spends. Nothing in this repository gives an agent signing authority.
- The time-weighted price sums use the price signed at each refresh for the whole interval since the previous one, so a keeper that only refreshes at chosen moments can tilt the average. Anyone can refresh, and frequent refreshes bound the effect; it is not tested yet.
- The hashrate is estimated from `blue_work`, which counts blue blocks only; red blocks' work is left out.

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
contracts/    accumulator.sil, collar.sil, vault.sil, share.sil, router.sil, inbox.sil
crates/       quorum-tx (wRPC, witness builder, fund), quorum-keeper (deploy, refresh)
tests/        TestConsensus tests: accumulator, collar, vault, share, router
agents/       data, price agent, QRM1, signed price source (pytest)
interfaces/   QRM1 reference vector
data/         market data downloaded on 28 Nov
docs/         DECISIONS.md, one dated line per decision
```
