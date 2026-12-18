//! Bitcoin header verification: the "light client" logic.
//!
//! Pure Rust with no Anchor types, so it runs the same on-chain (via the
//! sha256 syscall) and in host-side unit tests against real mainnet headers.

use crate::u256::U256;
use anchor_lang::solana_program::hash::hashv;

pub const HEADER_LEN: usize = 80;
/// Blocks per difficulty period.
pub const RETARGET_INTERVAL: u32 = 2016;
/// Two weeks, in seconds.
pub const TARGET_TIMESPAN: i64 = 14 * 24 * 60 * 60;
/// Max allowed clock drift for a header timestamp (Bitcoin uses 2 hours).
pub const MAX_FUTURE_DRIFT: i64 = 2 * 60 * 60;
/// Median-time-past window.
pub const MTP_WINDOW: u32 = 11;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtcError {
    BadPrevHash,
    BadBits,
    BadTarget,
    InsufficientWork,
    TimeTooOld,
    TimeTooNew,
    UnknownParent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u32,
    pub prev: [u8; 32],
    pub merkle_root: [u8; 32],
    pub time: u32,
    pub bits: u32,
    pub nonce: u32,
}

fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Header {
    pub fn parse(raw: &[u8; HEADER_LEN]) -> Header {
        let mut prev = [0u8; 32];
        prev.copy_from_slice(&raw[4..36]);
        let mut merkle_root = [0u8; 32];
        merkle_root.copy_from_slice(&raw[36..68]);
        Header {
            version: le_u32(&raw[0..4]),
            prev,
            merkle_root,
            time: le_u32(&raw[68..72]),
            bits: le_u32(&raw[72..76]),
            nonce: le_u32(&raw[76..80]),
        }
    }
}

/// Double SHA-256 of the 80-byte header, in Bitcoin's internal byte order
/// (reverse it to get the hex you see in block explorers).
pub fn block_hash(raw: &[u8; HEADER_LEN]) -> [u8; 32] {
    let first = hashv(&[raw]).to_bytes();
    hashv(&[&first]).to_bytes()
}

/// Bitcoin "compact" (nBits) -> full 256-bit target. Mirrors Core's SetCompact,
/// rejecting negative, overflowing or zero targets.
pub fn target_from_bits(bits: u32) -> Result<U256, BtcError> {
    let size = bits >> 24;
    let word = bits & 0x007f_ffff;
    let negative = word != 0 && (bits & 0x0080_0000) != 0;
    let overflow = word != 0
        && (size > 34 || (word > 0xff && size > 33) || (word > 0xffff && size > 32));
    if negative || overflow || word == 0 {
        return Err(BtcError::BadTarget);
    }
    Ok(if size <= 3 {
        U256::from_u64((word >> (8 * (3 - size))) as u64)
    } else {
        U256::from_u64(word as u64).shl(8 * (size - 3))
    })
}

/// Full target -> compact nBits. Mirrors Core's GetCompact.
pub fn bits_from_target(t: &U256) -> u32 {
    let mut size = (t.bits() + 7) / 8;
    let mut compact: u64 = if size <= 3 {
        t.low_u64() << (8 * (3 - size))
    } else {
        t.shr(8 * (size - 3)).low_u64()
    };
    if compact & 0x0080_0000 != 0 {
        compact >>= 8;
        size += 1;
    }
    (compact as u32) | (size << 24)
}

/// Expected work for a target: 2^256 / (target + 1), as Core computes it.
pub fn work_from_target(t: &U256) -> u128 {
    let (t1, overflow) = t.overflowing_add(&U256::ONE);
    if overflow {
        return 1;
    }
    let w = t.not().div(&t1).overflowing_add(&U256::ONE).0;
    if w.bits() > 128 {
        u128::MAX
    } else {
        w.low_u128()
    }
}

/// Difficulty retarget at a 2016-block boundary (mainnet rules, no timewarp fix).
pub fn retarget(last_bits: u32, period_first_time: u32, period_last_time: u32, pow_limit: &U256) -> Result<u32, BtcError> {
    let mut span = period_last_time as i64 - period_first_time as i64;
    span = span.clamp(TARGET_TIMESPAN / 4, TARGET_TIMESPAN * 4);
    let old = target_from_bits(last_bits)?;
    let mut new = old
        .checked_mul_u64(span as u64)
        .ok_or(BtcError::BadTarget)?
        .div_u64(TARGET_TIMESPAN as u64);
    if new > *pow_limit {
        new = *pow_limit;
    }
    Ok(bits_from_target(&new))
}

/// Network parameters. Mainnet in production; tests also use a "regtest"
/// profile so reorg logic can be exercised with cheap synthetic headers.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub pow_limit_bits: u32,
    pub retargeting: bool,
}

impl Params {
    pub const MAINNET: Params = Params { pow_limit_bits: 0x1d00_ffff, retargeting: true };
    pub const REGTEST: Params = Params { pow_limit_bits: 0x207f_ffff, retargeting: false };
    pub fn pow_limit(&self) -> U256 {
        target_from_bits(self.pow_limit_bits).unwrap()
    }
}

/// What the light client remembers about each accepted block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BlockMeta {
    pub hash: [u8; 32],
    pub chainwork: u128,
    pub height: u32,
    pub time: u32,
    pub bits: u32,
    /// Timestamp of the first block of this block's 2016-block period.
    pub period_start: u32,
}

/// Storage for recent blocks, indexed by height (a ring buffer on-chain).
pub trait BlockStore {
    fn get(&self, height: u32) -> Option<BlockMeta>;
}

/// Median of the previous (up to) 11 block timestamps on this branch.
pub fn median_time_past<S: BlockStore>(store: &S, parent: &BlockMeta) -> u32 {
    let mut times = [0u32; MTP_WINDOW as usize];
    let mut n = 0usize;
    let mut h = parent.height;
    loop {
        match store.get(h) {
            Some(m) => {
                times[n] = m.time;
                n += 1;
            }
            None => break,
        }
        if n == MTP_WINDOW as usize || h == 0 {
            break;
        }
        h -= 1;
    }
    if n == 0 {
        return 0;
    }
    let t = &mut times[..n];
    t.sort_unstable();
    t[n / 2]
}

/// Verify one header as a child of `parent`. Checks, in order:
/// link to parent, difficulty bits (incl. retarget), proof-of-work,
/// median-time-past and future-drift rules. Returns the new block's metadata.
pub fn verify_child<S: BlockStore>(
    store: &S,
    params: &Params,
    parent: &BlockMeta,
    raw: &[u8; HEADER_LEN],
    now: i64,
) -> Result<BlockMeta, BtcError> {
    let h = Header::parse(raw);
    if h.prev != parent.hash {
        return Err(BtcError::BadPrevHash);
    }
    let height = parent.height + 1;
    let pow_limit = params.pow_limit();
    let boundary = params.retargeting && height % RETARGET_INTERVAL == 0;
    let expected_bits = if boundary {
        retarget(parent.bits, parent.period_start, parent.time, &pow_limit)?
    } else {
        parent.bits
    };
    if h.bits != expected_bits {
        return Err(BtcError::BadBits);
    }
    let target = target_from_bits(h.bits)?;
    if target > pow_limit {
        return Err(BtcError::BadTarget);
    }
    let hash = block_hash(raw);
    if U256::from_le_bytes(&hash) > target {
        return Err(BtcError::InsufficientWork);
    }
    if h.time <= median_time_past(store, parent) {
        return Err(BtcError::TimeTooOld);
    }
    if (h.time as i64) > now + MAX_FUTURE_DRIFT {
        return Err(BtcError::TimeTooNew);
    }
    Ok(BlockMeta {
        hash,
        chainwork: parent.chainwork.saturating_add(work_from_target(&target)),
        height,
        time: h.time,
        bits: h.bits,
        period_start: if height % RETARGET_INTERVAL == 0 { h.time } else { parent.period_start },
    })
}

/// The draw: read the block hash as one big number (explorer byte order)
/// and take it modulo the number of tickets sold.
pub fn winning_ticket(hash_internal: &[u8; 32], tickets: u64) -> u64 {
    let mut r: u128 = 0;
    for b in hash_internal.iter().rev() {
        r = ((r << 8) | *b as u128) % tickets as u128;
    }
    r as u64
}

/// Explorer-style hex (byte-reversed). Host-side helper for tests and logs.
pub fn display_hex(hash_internal: &[u8; 32]) -> String {
    hash_internal.iter().rev().map(|b| format!("{:02x}", b)).collect()
}
