//! Tiny 256-bit unsigned integer, just enough for Bitcoin targets and work.
//! Limbs are little-endian: `0[0]` holds the lowest 64 bits.

use core::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct U256(pub [u64; 4]);

impl U256 {
    pub const ZERO: U256 = U256([0; 4]);
    pub const ONE: U256 = U256([1, 0, 0, 0]);
    pub const MAX: U256 = U256([u64::MAX; 4]);

    pub fn from_u64(v: u64) -> Self {
        U256([v, 0, 0, 0])
    }

    /// Interpret 32 bytes as a little-endian number (how Bitcoin hashes compare against targets).
    pub fn from_le_bytes(b: &[u8; 32]) -> Self {
        let mut l = [0u64; 4];
        for (i, limb) in l.iter_mut().enumerate() {
            let mut w = [0u8; 8];
            w.copy_from_slice(&b[i * 8..i * 8 + 8]);
            *limb = u64::from_le_bytes(w);
        }
        U256(l)
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0; 4]
    }

    pub fn bits(&self) -> u32 {
        for i in (0..4).rev() {
            if self.0[i] != 0 {
                return 64 * i as u32 + (64 - self.0[i].leading_zeros());
            }
        }
        0
    }

    pub fn low_u64(&self) -> u64 {
        self.0[0]
    }

    pub fn low_u128(&self) -> u128 {
        (self.0[0] as u128) | ((self.0[1] as u128) << 64)
    }

    pub fn shl(&self, n: u32) -> Self {
        if n >= 256 {
            return U256::ZERO;
        }
        let (limbs, bits) = ((n / 64) as usize, n % 64);
        let mut r = [0u64; 4];
        for i in (limbs..4).rev() {
            r[i] = self.0[i - limbs] << bits;
            if bits > 0 && i > limbs {
                r[i] |= self.0[i - limbs - 1] >> (64 - bits);
            }
        }
        U256(r)
    }

    pub fn shr(&self, n: u32) -> Self {
        if n >= 256 {
            return U256::ZERO;
        }
        let (limbs, bits) = ((n / 64) as usize, n % 64);
        let mut r = [0u64; 4];
        for i in 0..(4 - limbs) {
            r[i] = self.0[i + limbs] >> bits;
            if bits > 0 && i + limbs + 1 < 4 {
                r[i] |= self.0[i + limbs + 1] << (64 - bits);
            }
        }
        U256(r)
    }

    pub fn not(&self) -> Self {
        U256([!self.0[0], !self.0[1], !self.0[2], !self.0[3]])
    }

    pub fn overflowing_add(&self, o: &Self) -> (Self, bool) {
        let mut r = [0u64; 4];
        let mut carry = false;
        for i in 0..4 {
            let (s1, c1) = self.0[i].overflowing_add(o.0[i]);
            let (s2, c2) = s1.overflowing_add(carry as u64);
            r[i] = s2;
            carry = c1 || c2;
        }
        (U256(r), carry)
    }

    pub fn wrapping_sub(&self, o: &Self) -> Self {
        let mut r = [0u64; 4];
        let mut borrow = false;
        for i in 0..4 {
            let (d1, b1) = self.0[i].overflowing_sub(o.0[i]);
            let (d2, b2) = d1.overflowing_sub(borrow as u64);
            r[i] = d2;
            borrow = b1 || b2;
        }
        U256(r)
    }

    /// Multiply by a u64; returns None on overflow.
    pub fn checked_mul_u64(&self, m: u64) -> Option<Self> {
        let mut r = [0u64; 4];
        let mut carry: u128 = 0;
        for i in 0..4 {
            let p = (self.0[i] as u128) * (m as u128) + carry;
            r[i] = p as u64;
            carry = p >> 64;
        }
        if carry != 0 {
            None
        } else {
            Some(U256(r))
        }
    }

    pub fn div_u64(&self, d: u64) -> Self {
        let mut r = [0u64; 4];
        let mut rem: u128 = 0;
        for i in (0..4).rev() {
            let cur = (rem << 64) | self.0[i] as u128;
            r[i] = (cur / d as u128) as u64;
            rem = cur % d as u128;
        }
        U256(r)
    }

    /// Long division (shift-subtract). `d` must be non-zero.
    pub fn div(&self, d: &Self) -> Self {
        if d > self {
            return U256::ZERO;
        }
        let shift = self.bits() - d.bits();
        let mut rem = *self;
        let mut div = d.shl(shift);
        let mut q = U256::ZERO;
        let mut i = shift as i64;
        while i >= 0 {
            if rem >= div {
                rem = rem.wrapping_sub(&div);
                q.0[(i / 64) as usize] |= 1u64 << (i % 64);
            }
            div = div.shr(1);
            i -= 1;
        }
        q
    }
}

impl PartialOrd for U256 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for U256 {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..4).rev() {
            match self.0[i].cmp(&other.0[i]) {
                Ordering::Equal => continue,
                o => return o,
            }
        }
        Ordering::Equal
    }
}
