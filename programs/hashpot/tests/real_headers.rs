//! Light-client tests against REAL Bitcoin mainnet headers.
//! Fixture sources: tests/fixtures/SOURCES.md

use hashpot::btc::{self, BlockMeta, BlockStore, BtcError, Params};
use hashpot::u256::U256;
use hashpot::{HashpotError, Relay, RING};
use std::collections::HashMap;

const CHAIN_0_438: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mainnet_0_438.txt"));
const SINGLES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mainnet_singles.json"));
const BOUNDARIES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/mainnet_retarget_boundaries.txt"));

/// Far in the future relative to every fixture timestamp.
const NOW: i64 = 1_800_000_000;

fn raw(hex_str: &str) -> [u8; 80] {
    hex::decode(hex_str.trim()).unwrap().try_into().unwrap()
}

fn chain() -> Vec<[u8; 80]> {
    CHAIN_0_438.lines().filter(|l| !l.is_empty()).map(raw).collect()
}

fn singles() -> HashMap<u32, [u8; 80]> {
    SINGLES
        .lines()
        .filter_map(|l| {
            let l = l.trim().trim_end_matches(',');
            let (k, v) = l.split_once(':')?;
            Some((k.trim().trim_matches('"').parse().ok()?, raw(v.trim().trim_matches('"'))))
        })
        .collect()
}

fn boundaries() -> Vec<(u32, [u8; 80])> {
    BOUNDARIES
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (h, x) = l.split_once(' ').unwrap();
            (h.parse().unwrap(), raw(x))
        })
        .collect()
}

fn meets_own_target(r: &[u8; 80]) -> bool {
    let h = btc::Header::parse(r);
    let target = btc::target_from_bits(h.bits).unwrap();
    U256::from_le_bytes(&btc::block_hash(r)) <= target
}

/// Simple in-memory store for testing `verify_child`.
#[derive(Default)]
struct MapStore(HashMap<u32, BlockMeta>);
impl BlockStore for MapStore {
    fn get(&self, h: u32) -> Option<BlockMeta> {
        self.0.get(&h).copied()
    }
}

fn genesis_meta(r: &[u8; 80]) -> BlockMeta {
    let h = btc::Header::parse(r);
    BlockMeta { hash: btc::block_hash(r), chainwork: 0, height: 0, time: h.time, bits: h.bits, period_start: h.time }
}

#[test]
fn genesis_block_hash_is_the_famous_one() {
    let c = chain();
    assert_eq!(
        btc::display_hex(&btc::block_hash(&c[0])),
        "000000000019d6689c085ae165831e934ff763ae46a2a6c172b3f1b60a8ce26f"
    );
    assert!(meets_own_target(&c[0]));
}

#[test]
fn first_439_mainnet_blocks_link_and_pass_pow() {
    let c = chain();
    assert_eq!(c.len(), 439);
    let mut store = MapStore::default();
    let mut parent = genesis_meta(&c[0]);
    store.0.insert(0, parent);
    for (i, r) in c.iter().enumerate().skip(1) {
        let m = btc::verify_child(&store, &Params::MAINNET, &parent, r, NOW)
            .unwrap_or_else(|e| panic!("block {i} rejected: {e:?}"));
        assert_eq!(m.height, i as u32);
        store.0.insert(m.height, m);
        parent = m;
    }
    assert_eq!(btc::display_hex(&parent.hash), "0000000025c6b644f8add734be7e666fa4afa43ca0204d623a0c0b1fd2104c7a");
    // Work of a difficulty-1 block is 0x100010001; 438 of them since genesis.
    assert_eq!(parent.chainwork, 438 * 0x1_0001_0001u128);
}

#[test]
fn tampered_headers_are_rejected() {
    let c = chain();
    let mut store = MapStore::default();
    let g = genesis_meta(&c[0]);
    store.0.insert(0, g);

    // Change one bit of the nonce: proof-of-work no longer holds.
    let mut bad = c[1];
    bad[79] ^= 1;
    assert_eq!(btc::verify_child(&store, &Params::MAINNET, &g, &bad, NOW), Err(BtcError::InsufficientWork));

    // Claim an easier difficulty than the chain requires.
    let mut easy = c[1];
    easy[72..76].copy_from_slice(&0x1d01_ffffu32.to_le_bytes());
    assert_eq!(btc::verify_child(&store, &Params::MAINNET, &g, &easy, NOW), Err(BtcError::BadBits));

    // Skip a block: block 2 does not link to genesis.
    assert_eq!(btc::verify_child(&store, &Params::MAINNET, &g, &c[2], NOW), Err(BtcError::BadPrevHash));

    // A header from the future (relative to "now") is refused.
    let then = btc::Header::parse(&c[1]).time as i64 - 3 * 3600;
    assert_eq!(btc::verify_child(&store, &Params::MAINNET, &g, &c[1], then), Err(BtcError::TimeTooNew));
}

#[test]
fn modern_single_blocks_pass_pow_at_their_difficulty() {
    let s = singles();
    let expect = [
        (169482, "0000000000000756935f1ee9d5987857b604046f846d3df56d024cdb5f368665"),
        (227835, "00000000000001aa077d7aa84c532a4d69bdbff519609d1da0835261b7a74eb6"),
        (227836, "00000000000000d0dfd4c9d588d325dce4f32c1b31b7c0064cba7025a9b9adcc"),
        (363703, "0000000000000000011b2a4cb91b63886ffe0d2263fd17ac5a9b902a219e0a14"),
        (370661, "00000000000000001416a613602d73bbe5c79170fd8f39d509896b829cf9021e"),
        (383616, "00000000000000000aab6a2b34e979b09ca185584bd1aecf204f24d150ff55e9"),
        (481815, "000000000000000000893c019d81f2d48ee33892c12428f3121bbd16ed6db926"),
        (481829, "000000000000000000917cba69f69b758fe396c8e30ae97bbcf08c4eb975e726"),
    ];
    for (h, hash) in expect {
        let r = s[&h];
        assert_eq!(btc::display_hex(&btc::block_hash(&r)), hash, "block {h}");
        assert!(meets_own_target(&r), "block {h} PoW");
    }
    // 481815 and 481829 sit either side of the retarget at 481824: different bits.
    assert_eq!(btc::Header::parse(&s[&481815]).bits, 0x1801_30e0);
    assert_eq!(btc::Header::parse(&s[&481829]).bits, 0x1801_3ce9);
}

#[test]
fn consecutive_pair_227835_227836() {
    let s = singles();
    let p = s[&227835];
    let ph = btc::Header::parse(&p);
    let parent = BlockMeta {
        hash: btc::block_hash(&p),
        chainwork: 0,
        height: 227835,
        time: ph.time,
        bits: ph.bits,
        period_start: 0, // not needed: 227836 is not a retarget height
    };
    let mut store = MapStore::default();
    store.0.insert(227835, parent);
    let m = btc::verify_child(&store, &Params::MAINNET, &parent, &s[&227836], NOW).unwrap();
    assert_eq!(m.height, 227836);
}

#[test]
fn every_retarget_block_2016_to_878976_passes_pow() {
    let b = boundaries();
    assert_eq!(b.len(), 436);
    for (h, r) in &b {
        assert_eq!(h % 2016, 0);
        assert!(meets_own_target(r), "PoW failed at {h}");
        // Compact encoding round-trips for every real difficulty in history.
        let bits = btc::Header::parse(r).bits;
        assert_eq!(btc::bits_from_target(&btc::target_from_bits(bits).unwrap()), bits);
    }
}

#[test]
fn retarget_math_matches_bitcoin_core_vectors() {
    let limit = Params::MAINNET.pow_limit();
    // Block 32256: first ever difficulty increase (blocks 30240..32255).
    assert_eq!(btc::retarget(0x1d00ffff, 1261130161, 1262152739, &limit).unwrap(), 0x1d00d86a);
    // Block 68544: clamped at 4x harder (period took < 3.5 days).
    assert_eq!(btc::retarget(0x1c05a3f4, 1279008237, 1279297671, &limit).unwrap(), 0x1c0168fd);
    // Block 2016: would get easier, but is capped at the proof-of-work limit.
    assert_eq!(btc::retarget(0x1d00ffff, 1231006505, 1233061996, &limit).unwrap(), 0x1d00ffff);
    // Upper clamp (4x easier); Core's synthetic vector.
    assert_eq!(btc::retarget(0x1c387f6f, 1263163443, 1269211443, &limit).unwrap(), 0x1d00e1fd);
}

/// The light client crosses real retarget boundaries: given the last block of
/// a period (timestamps from Bitcoin Core's tests) it accepts the REAL first
/// block of the next period only with the newly computed difficulty.
#[test]
fn crosses_real_retarget_boundaries() {
    let b: HashMap<u32, [u8; 80]> = boundaries().into_iter().collect();
    // (boundary height, period first-block time, last-block time, old bits, new bits)
    let cases = [
        (2016u32, 1231006505u32, 1233061996u32, 0x1d00ffffu32, 0x1d00ffffu32),
        (32256, 1261130161, 1262152739, 0x1d00ffff, 0x1d00d86a),
        (68544, 1279008237, 1279297671, 0x1c05a3f4, 0x1c0168fd),
    ];
    for (height, first_t, last_t, old_bits, new_bits) in cases {
        let r = b[&height];
        let parent = BlockMeta {
            hash: btc::Header::parse(&r).prev, // the real hash of block height-1
            chainwork: 0,
            height: height - 1,
            time: last_t,
            bits: old_bits,
            period_start: first_t,
        };
        let mut store = MapStore::default();
        store.0.insert(parent.height, parent);
        let m = btc::verify_child(&store, &Params::MAINNET, &parent, &r, NOW)
            .unwrap_or_else(|e| panic!("boundary {height} rejected: {e:?}"));
        assert_eq!(m.bits, new_bits);
        assert_eq!(m.period_start, btc::Header::parse(&r).time, "new period starts here");

        // Same header, but if the parent claimed a different period start,
        // the expected difficulty changes and the real header is refused.
        if height == 32256 {
            let liar = BlockMeta { period_start: first_t + 86_400, ..parent };
            assert_eq!(btc::verify_child(&store, &Params::MAINNET, &liar, &r, NOW), Err(BtcError::BadBits));
        }
    }
}

#[test]
fn draw_is_hash_mod_tickets() {
    let s = singles();
    let hash = btc::block_hash(&s[&481829]);
    // Cross-check with plain big-integer maths done independently
    // (python: int("000...e726",16) % n).
    let n = 1_000_003u64;
    let want = {
        let hex_s = btc::display_hex(&hash);
        let mut r: u128 = 0;
        for c in hex_s.chars() {
            r = (r * 16 + c.to_digit(16).unwrap() as u128) % n as u128;
        }
        r as u64
    };
    assert_eq!(btc::winning_ticket(&hash, n), want);
    assert_eq!(btc::winning_ticket(&hash, 1), 0);
}

// ------------------------------------------------- on-chain Relay state machine

fn new_relay(checkpoint: &BlockMeta) -> Box<Relay> {
    let mut r: Box<Relay> = Box::new(bytemuck_zeroed());
    r.checkpoint_height = checkpoint.height;
    r.put(checkpoint);
    r.tip_height = checkpoint.height;
    r
}

fn bytemuck_zeroed() -> Relay {
    // Relay is a zero-copy (Pod) account: all-zero bytes are a valid value.
    unsafe { std::mem::zeroed() }
}

#[test]
fn relay_ingests_real_chain_in_batches_of_ten() {
    let c = chain();
    let mut relay = new_relay(&genesis_meta(&c[0]));
    for batch in c[1..].chunks(10) {
        relay.apply_headers(&Params::MAINNET, batch, NOW).unwrap();
    }
    assert_eq!(relay.tip_height, 438);
    assert_eq!(relay.headers_accepted, 438);
    // Only the last RING blocks are remembered.
    assert!(relay.get(438).is_some());
    assert!(relay.get(438 - RING as u32 + 1).is_some());
    assert!(relay.get(438 - RING as u32).is_none());
    // Re-sending an already known header adds no work, so it is refused.
    assert_eq!(relay.apply_headers(&Params::MAINNET, &c[438..439], NOW).unwrap_err(), HashpotError::NotHeavier);
}

#[test]
fn relay_rejects_a_bad_header_in_the_middle_of_a_batch() {
    let c = chain();
    let mut relay = new_relay(&genesis_meta(&c[0]));
    let mut batch: Vec<[u8; 80]> = c[1..6].to_vec();
    batch[3][79] ^= 0xff; // break PoW of block 4
    let err = relay.apply_headers(&Params::MAINNET, &batch, NOW).unwrap_err();
    assert_eq!(err, HashpotError::InsufficientWork);
    // (On-chain the whole transaction reverts; here we only check the error.)
}

/// Mine a regtest-difficulty header (target ~2^255, so ~2 tries per block).
fn mine(prev: [u8; 32], time: u32, tag: u8) -> [u8; 80] {
    let mut r = [0u8; 80];
    r[0..4].copy_from_slice(&4u32.to_le_bytes());
    r[4..36].copy_from_slice(&prev);
    r[36] = tag;
    r[68..72].copy_from_slice(&time.to_le_bytes());
    r[72..76].copy_from_slice(&0x207f_ffffu32.to_le_bytes());
    for nonce in 0u32.. {
        r[76..80].copy_from_slice(&nonce.to_le_bytes());
        if meets_own_target(&r) {
            return r;
        }
    }
    unreachable!()
}

fn mine_chain(from: [u8; 32], t0: u32, n: usize, tag: u8) -> Vec<[u8; 80]> {
    let mut out = Vec::new();
    let mut prev = from;
    for i in 0..n {
        let h = mine(prev, t0 + 600 * (i as u32 + 1), tag);
        prev = btc::block_hash(&h);
        out.push(h);
    }
    out
}

#[test]
fn relay_follows_the_heaviest_chain_on_reorg() {
    let g = mine([0u8; 32], 1_700_000_000, 0);
    let gm = BlockMeta {
        hash: btc::block_hash(&g),
        chainwork: 0,
        height: 0,
        time: 1_700_000_000,
        bits: 0x207f_ffff,
        period_start: 1_700_000_000,
    };
    let p = Params::REGTEST;
    let mut relay = new_relay(&gm);

    // Branch A: 5 blocks.
    let a = mine_chain(gm.hash, gm.time, 5, 0xA);
    relay.apply_headers(&p, &a, NOW).unwrap();
    assert_eq!(relay.tip_height, 5);
    let a3 = relay.get(3).unwrap().hash;

    // Branch B forks after block 2 with only 2 blocks: lighter, refused.
    let fork = btc::block_hash(&a[1]);
    let b = mine_chain(fork, gm.time + 1200, 4, 0xB);
    assert_eq!(relay.apply_headers(&p, &b[..2], NOW).unwrap_err(), HashpotError::NotHeavier);

    // A failed instruction reverts on-chain; emulate that by rebuilding state.
    let mut relay = new_relay(&gm);
    relay.apply_headers(&p, &a, NOW).unwrap();

    // Branch B with 4 blocks (height 6) beats A (height 5): reorg.
    let (_, tip, forked) = relay.apply_headers(&p, &b, NOW).unwrap();
    assert!(forked);
    assert_eq!(tip.height, 6);
    assert_eq!(relay.reorgs, 1);
    assert_ne!(relay.get(3).unwrap().hash, a3, "height 3 now holds branch B");
    assert_eq!(relay.get(6).unwrap().hash, btc::block_hash(&b[3]));
}
