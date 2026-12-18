# HASHPOT

**The world's most expensive dice roll.**

Live demo: https://hashpot-web.vercel.app (redeploys automatically on every push to `main`)

A Solana jackpot whose winner is picked by Bitcoin itself: every Bitcoin block's hash draws the winner, so trillions of dollars of mining power roll the dice and nobody, not even us, can rig it.

---

## What it is, in plain words

1. Each round points at a future Bitcoin block, about an hour away (say block 975,418).
2. People buy tickets on Solana, 0.01 SOL each. Sales stop 3 blocks before that block, so nobody can buy after the answer exists.
3. Volunteers called **relayers** copy each new Bitcoin block's 80-byte "header" onto Solana. Our Solana program re-checks it the way Bitcoin does (real proof-of-work, linked to the previous block, correct difficulty). A fake block fails. Relayers earn a small SOL tip.
4. When the target block has 6 blocks on top of it, anyone can press **draw**:
   `winning ticket = block hash mod tickets sold`.
   The winner is paid automatically. Anyone can check the hash on mempool.space.

**Why it can't be rigged:** the only person who can influence a block hash is the miner who found it, and their only move is to throw the block away, which costs them the block reward (3.125 BTC + fees, about $315k at $100k BTC). HASHPOT caps every pot at about a quarter of that, so cheating always loses money. One Bitcoin block decides one round at most.

---

## What's in this folder

| Folder | What it is | Real or demo? |
|---|---|---|
| `web/index.html` | The website (one file). | **Demo.** Rounds, wallet, pots, history and leaderboard are simulated. The "Watch the draw" section uses **real** Bitcoin blocks and real SHA-256 math in the browser. |
| `programs/hashpot/` | The Solana program (Rust, Anchor 0.31): Bitcoin light client + rounds + tickets + draw + payouts + refunds. | **Real code.** Builds and passes tests. Not audited, not deployed. |
| `programs/hashpot/tests/real_headers.rs` | 12 tests against real Bitcoin mainnet headers. | Real. |
| `tests/hashpot.ts` | 11 end-to-end tests on a local Solana validator (relay real headers, run a full round, pay the winner). | Real. |
| `relayer/relay.ts` | The relayer bot: reads new blocks from mempool.space, posts headers to Solana, handles reorgs. | Real code; run against devnet before mainnet. |
| `tests/fixtures/` | Real Bitcoin headers used by the tests, with sources. | Real. |

### Test results (run in this repo)

- `cargo test -p hashpot --test real_headers`: **12/12 pass**. Covers blocks 0 to 438 chained one by one, 8 modern blocks (2012 to 2017), all 436 difficulty-change blocks from 2016 to 878,976, the retarget formula checked against Bitcoin Core's own test numbers, three real retarget crossings (blocks 2016, 32256, 68544), tampered headers, reorgs to a heavier chain.
- `anchor test`: **11/11 pass** on a local validator. Relaying 10 real headers in one transaction used **48,661 compute units** (the limit is 1.4 million).
- Honest gap: a fully consecutive real chain across a retarget boundary would need ~2,016 headers in a row. The fixtures only have the boundary blocks plus Bitcoin Core's real timestamps, so the crossing tests start from a parent built from those real values instead.

---

## How the money flows (per pot)

| Share | Where it goes |
|---|---|
| 90% | The winner, paid by the program at draw time. |
| 5% | Burn vault: the team uses it to buy $HASH on the market and burn it. |
| 3% | Rollover vault: seeds future rounds. Code can't withdraw it, only use it as seed. |
| 2% | Treasury: relayer tips, the draw tip, audits, running costs. |

The program refuses any split that gives the winner less than 80%.

### $HASH (proposal)
- Fixed supply 1,000,000,000. 70% fair launch, 15% rewards (24-month release), 10% team (1-year lock, 2-year unlock), 5% liquidity.
- Holder perks (free tickets paid by the treasury, mega-round multipliers) are **phase 2: not in the program yet.**
- $HASH is not a share of profits. Its value depends on people playing.

---

## Risks, said straight

- **Legal.** Lotteries are licensed or banned in many places (including most US states and the UK without a licence). Get a gaming lawyer before mainnet. Plan an age gate (18+), region blocking, and terms. A "no-loss" mode (players stake, only the yield is the prize) is on the roadmap and may be easier to offer in some places.
- **Not audited.** Don't put real money in before an independent audit.
- **Relay liveness.** If every relayer stops, sales pause by themselves (the newest block must be under 45 minutes old). Run your own relayer anyway. During the brief gap between a lazy relay and that pause, there's a small window. A stricter "timestamp mode" is on the roadmap.
- **Deep reorgs.** The draw waits 6 blocks. A reorg deeper than that after the draw wouldn't be undone (same assumption exchanges make).
- **Cap drift.** The cap is set in SOL. If BTC falls or SOL rises a lot, the team must lower it. Keep it at ≤25% of one block reward.
- **Admin powers.** The admin can pause, change price, cap and fees (within limits), and sweep the burn/treasury vaults. The admin can never choose a winner or touch a round's pot. Put the admin and upgrade keys in a multisig.
- **Relay memory.** The program remembers the last 144 blocks (~1 day). If a round isn't drawn by then, anyone can switch it to refunds.

---

## Launch checklist

**Before devnet**
- [ ] Install Solana CLI 2.2 and Anchor 0.31.1.
- [ ] `anchor build` then `anchor deploy --provider.cluster devnet`.
- [ ] Initialize with a recent, deeply buried checkpoint block (e.g. the last retarget block). For mainnet use `maxTipAgeSecs = 2700` (45 minutes).
- [ ] Run `npm run relay -- --rpc https://api.devnet.solana.com` on a small server and leave it running.

**Before mainnet**
- [ ] Independent audit of `programs/hashpot`.
- [ ] Legal opinion per launch country; age gate; region blocking; terms and privacy policy.
- [ ] Admin key and program upgrade authority moved to a multisig (e.g. Squads) with a time delay.
- [ ] Set the pot cap: `0.25 × 3.155 BTC × BTC price ÷ SOL price`. Review weekly.
- [ ] Fund the treasury so relayer tips can be paid from day one.
- [ ] Run at least two relayers on different providers.
- [ ] Hook the website to the real program (replace the demo engine in `web/index.html`).
- [ ] Start with low caps for a beta, then raise.

**Launch day**
- [ ] Open the first round. Watch the first full draw end to end. Verify it on mempool.space publicly.

---

## For developers

```bash
# host tests against real Bitcoin headers
cargo test -p hashpot --test real_headers

# on-chain build (Solana platform-tools ship Rust 1.84; Cargo.lock is pinned to match)
cargo build-sbf --manifest-path programs/hashpot/Cargo.toml
anchor idl build -p hashpot -o target/idl/hashpot.json -t target/types/hashpot.ts

# end-to-end on a local validator
npm install
solana-test-validator --reset --bpf-program $(solana-keygen pubkey target/deploy/hashpot-keypair.json) target/deploy/hashpot.so &
anchor test --skip-build --skip-local-validator --skip-deploy
```

Instructions: `initialize`, `update_config`, `submit_headers` (1 to 10 headers), `open_round(target_height)`, `buy_tickets(count)`, `draw`, `claim`, `expire`, `refund`, `close_entry`, `sweep`.

From the team behind Satblink and Graduate.
