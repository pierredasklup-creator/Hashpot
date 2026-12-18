//! HASHPOT: a Solana jackpot whose winner is picked by a Bitcoin block hash.
//!
//! Three parts live in this one program:
//!  1. A Bitcoin light client ("relay"): anyone submits 80-byte Bitcoin block
//!     headers; the program checks proof-of-work, the chain link, difficulty
//!     retargets and timestamps, and keeps the last `RING` blocks.
//!  2. Rounds: each round targets a future Bitcoin height H. Tickets are sold
//!     in SOL until H-3 is relayed (or a timer runs out).
//!  3. The draw: once H has 6 confirmations, anyone calls `draw`.
//!     winning ticket = blockhash(H) mod tickets_sold.

use anchor_lang::prelude::*;
use anchor_lang::system_program;

pub mod btc;
pub mod u256;

use btc::{BlockMeta, BlockStore, BtcError, Params, HEADER_LEN};

declare_id!("GSbbo7RHSVpzZudjNy5TVEqnpRrqJ7ngyTrd3R8xidWu");

/// How many recent Bitcoin blocks the relay remembers (~24 hours).
pub const RING: usize = 144;
/// Max headers accepted in one transaction (keeps us inside tx size + compute).
pub const MAX_HEADERS_PER_TX: usize = 10;
pub const BPS: u64 = 10_000;

pub const SEED_CONFIG: &[u8] = b"config";
pub const SEED_RELAY: &[u8] = b"relay";
pub const SEED_TREASURY: &[u8] = b"treasury";
pub const SEED_BURN: &[u8] = b"burn";
pub const SEED_ROLLOVER: &[u8] = b"rollover";
pub const SEED_ROUND: &[u8] = b"round";
pub const SEED_ENTRY: &[u8] = b"entry";
pub const SEED_RELAYER: &[u8] = b"relayer";

#[program]
pub mod hashpot {
    use super::*;

    /// One-time setup. The relay starts from a trusted checkpoint header
    /// (pick a block that is already deeply buried).
    pub fn initialize(ctx: Context<Initialize>, p: InitParams) -> Result<()> {
        validate_split(p.winner_bps, p.burn_bps, p.rollover_bps, p.treasury_bps)?;
        require!(p.ticket_price > 0 && p.max_pot >= p.ticket_price, HashpotError::BadConfig);
        require!(p.confirmations >= 1 && (p.confirmations as usize) < RING, HashpotError::BadConfig);

        let cfg = &mut ctx.accounts.config;
        cfg.admin = ctx.accounts.admin.key();
        cfg.ticket_price = p.ticket_price;
        cfg.max_pot = p.max_pot;
        cfg.seed_max = p.seed_max;
        cfg.sales_close_blocks = p.sales_close_blocks;
        cfg.confirmations = p.confirmations;
        cfg.max_sale_secs = p.max_sale_secs;
        cfg.max_tip_age_secs = p.max_tip_age_secs;
        cfg.winner_bps = p.winner_bps;
        cfg.burn_bps = p.burn_bps;
        cfg.rollover_bps = p.rollover_bps;
        cfg.treasury_bps = p.treasury_bps;
        cfg.relayer_tip = p.relayer_tip;
        cfg.draw_tip = p.draw_tip;
        cfg.paused = false;
        cfg.bump = ctx.bumps.config;

        ctx.accounts.treasury.bump = ctx.bumps.treasury;
        ctx.accounts.burn_vault.bump = ctx.bumps.burn_vault;
        ctx.accounts.rollover.bump = ctx.bumps.rollover;

        let hdr = btc::Header::parse(&p.checkpoint_header);
        btc::target_from_bits(hdr.bits).map_err(btc_err)?;
        let meta = BlockMeta {
            hash: btc::block_hash(&p.checkpoint_header),
            chainwork: 0,
            height: p.checkpoint_height,
            time: hdr.time,
            bits: hdr.bits,
            period_start: p.checkpoint_period_start,
        };
        let mut relay = ctx.accounts.relay.load_init()?;
        relay.checkpoint_height = p.checkpoint_height;
        relay.put(&meta);
        relay.tip_height = p.checkpoint_height;
        Ok(())
    }

    pub fn update_config(ctx: Context<AdminOnly>, p: ConfigUpdate) -> Result<()> {
        validate_split(p.winner_bps, p.burn_bps, p.rollover_bps, p.treasury_bps)?;
        require!(p.ticket_price > 0 && p.max_pot >= p.ticket_price, HashpotError::BadConfig);
        let cfg = &mut ctx.accounts.config;
        cfg.ticket_price = p.ticket_price;
        cfg.max_pot = p.max_pot;
        cfg.seed_max = p.seed_max;
        cfg.sales_close_blocks = p.sales_close_blocks;
        cfg.max_sale_secs = p.max_sale_secs;
        cfg.max_tip_age_secs = p.max_tip_age_secs;
        cfg.winner_bps = p.winner_bps;
        cfg.burn_bps = p.burn_bps;
        cfg.rollover_bps = p.rollover_bps;
        cfg.treasury_bps = p.treasury_bps;
        cfg.relayer_tip = p.relayer_tip;
        cfg.draw_tip = p.draw_tip;
        cfg.paused = p.paused;
        Ok(())
    }

    /// Relay Bitcoin headers. Extends the tip, or switches to a heavier
    /// competing branch (reorg) that forks from a block we still remember.
    pub fn submit_headers(ctx: Context<SubmitHeaders>, headers: Vec<[u8; HEADER_LEN]>) -> Result<()> {
        require!(!headers.is_empty() && headers.len() <= MAX_HEADERS_PER_TX, HashpotError::BadHeaderCount);
        let now = Clock::get()?.unix_timestamp;
        let (old_tip, new_tip, forked) = {
            let mut relay = ctx.accounts.relay.load_mut()?;
            relay.apply_headers(&Params::MAINNET, &headers, now)?
        };

        // Pay the relayer for every new height (not for re-submitting old ones).
        let fresh = new_tip.height.saturating_sub(old_tip.height) as u64;
        let tip_due = fresh.saturating_mul(ctx.accounts.config.relayer_tip);
        let tip = tip_due.min(spare_lamports(&ctx.accounts.treasury.to_account_info())?);
        if tip > 0 {
            move_lamports(&ctx.accounts.treasury.to_account_info(), &ctx.accounts.relayer.to_account_info(), tip)?;
        }
        let stats = &mut ctx.accounts.relayer_stats;
        stats.relayer = ctx.accounts.relayer.key();
        stats.bump = ctx.bumps.relayer_stats;
        stats.headers += fresh;
        stats.tips_earned += tip;

        emit!(HeadersAccepted {
            relayer: stats.relayer,
            new_tip_height: new_tip.height,
            new_tip_hash: new_tip.hash,
            count: headers.len() as u32,
            reorg: forked,
            tip_paid: tip,
        });
        Ok(())
    }

    /// Open a round that will be decided by Bitcoin block `target_height`.
    /// One round per height, so a single block never decides two pots.
    pub fn open_round(ctx: Context<OpenRound>, target_height: u32) -> Result<()> {
        let cfg = &ctx.accounts.config;
        require!(!cfg.paused, HashpotError::Paused);
        let now = Clock::get()?.unix_timestamp;
        let tip = fresh_tip(&ctx.accounts.relay, cfg, now)?;
        require!(target_height > tip.saturating_add(cfg.sales_close_blocks), HashpotError::TooLate);
        require!(target_height <= tip.saturating_add(btc::RETARGET_INTERVAL), HashpotError::TooFarAhead);

        // Seed the pot from the rollover vault (never above half the cap).
        let rollover_ai = ctx.accounts.rollover.to_account_info();
        let seed = spare_lamports(&rollover_ai)?.min(cfg.seed_max).min(cfg.max_pot / 2);
        if seed > 0 {
            move_lamports(&rollover_ai, &ctx.accounts.round.to_account_info(), seed)?;
        }
        let round = &mut ctx.accounts.round;
        round.target_height = target_height;
        round.opened_at = now;
        round.sales_close_ts = now.saturating_add(cfg.max_sale_secs);
        round.ticket_price = cfg.ticket_price;
        round.max_pot = cfg.max_pot;
        round.seed = seed;
        round.pot = seed;
        round.status = RoundStatus::Open as u8;
        round.bump = ctx.bumps.round;
        ctx.accounts.config.rounds_opened += 1;
        emit!(RoundOpened { target_height, seed, ticket_price: round.ticket_price });
        Ok(())
    }

    /// Buy `count` tickets. Each purchase is one "entry" holding a contiguous
    /// ticket range, so a draw is O(1) no matter how many tickets exist.
    pub fn buy_tickets(ctx: Context<BuyTickets>, count: u64) -> Result<()> {
        require!(count > 0, HashpotError::BadTicketCount);
        let cfg = &ctx.accounts.config;
        let round = &mut ctx.accounts.round;
        require!(round.status == RoundStatus::Open as u8, HashpotError::RoundNotOpen);
        // Sales close once block H-3 is relayed, or when the timer runs out,
        // so nobody can buy after the winning hash could be known.
        let now = Clock::get()?.unix_timestamp;
        let tip = fresh_tip(&ctx.accounts.relay, cfg, now)?;
        require!(tip.saturating_add(cfg.sales_close_blocks) < round.target_height, HashpotError::SalesClosed);
        require!(now < round.sales_close_ts, HashpotError::SalesClosed);

        let cost = count.checked_mul(round.ticket_price).ok_or(HashpotError::MathOverflow)?;
        let new_pot = round.pot.checked_add(cost).ok_or(HashpotError::MathOverflow)?;
        require!(new_pot <= round.max_pot, HashpotError::SoldOut);

        system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                system_program::Transfer {
                    from: ctx.accounts.buyer.to_account_info(),
                    to: round.to_account_info(),
                },
            ),
            cost,
        )?;

        let entry = &mut ctx.accounts.entry;
        entry.round = round.key();
        entry.buyer = ctx.accounts.buyer.key();
        entry.index = round.entries;
        entry.first_ticket = round.tickets;
        entry.count = count;
        entry.bump = ctx.bumps.entry;

        round.tickets += count;
        round.entries += 1;
        round.pot = new_pot;
        emit!(TicketsBought {
            target_height: round.target_height,
            buyer: entry.buyer,
            first_ticket: entry.first_ticket,
            count,
        });
        Ok(())
    }

    /// Anyone can call once block H has `confirmations` on the relay.
    /// winning ticket = blockhash(H) mod tickets.
    pub fn draw(ctx: Context<Draw>) -> Result<()> {
        let cfg = &ctx.accounts.config;
        let round = &mut ctx.accounts.round;
        require!(round.status == RoundStatus::Open as u8, HashpotError::RoundNotOpen);
        let block = {
            let relay = ctx.accounts.relay.load()?;
            let needed = round.target_height.saturating_add(cfg.confirmations.saturating_sub(1));
            require!(relay.tip_height >= needed, HashpotError::NotEnoughConfirmations);
            relay.get(round.target_height).ok_or(HashpotError::HashUnavailable)?
        };
        round.block_hash = block.hash;
        let round_ai = round.to_account_info();

        if round.tickets == 0 {
            // Nobody played: the seed goes back to the rollover vault.
            move_lamports(&round_ai, &ctx.accounts.rollover.to_account_info(), round.pot)?;
            round.status = RoundStatus::Empty as u8;
            emit!(RoundDrawn { target_height: round.target_height, block_hash: block.hash, tickets: 0, winning_ticket: 0, payout: 0 });
            return Ok(());
        }

        let pot = round.pot;
        let payout = bps(pot, cfg.winner_bps);
        let burn = bps(pot, cfg.burn_bps);
        let roll = bps(pot, cfg.rollover_bps);
        let treasury_cut = pot - payout - burn - roll;
        let caller_tip = cfg.draw_tip.min(treasury_cut);

        move_lamports(&round_ai, &ctx.accounts.burn_vault.to_account_info(), burn)?;
        move_lamports(&round_ai, &ctx.accounts.rollover.to_account_info(), roll)?;
        move_lamports(&round_ai, &ctx.accounts.treasury.to_account_info(), treasury_cut - caller_tip)?;
        if caller_tip > 0 {
            move_lamports(&round_ai, &ctx.accounts.caller.to_account_info(), caller_tip)?;
        }

        round.winning_ticket = btc::winning_ticket(&block.hash, round.tickets);
        round.payout = payout;
        round.status = RoundStatus::Drawn as u8;
        emit!(RoundDrawn {
            target_height: round.target_height,
            block_hash: block.hash,
            tickets: round.tickets,
            winning_ticket: round.winning_ticket,
            payout,
        });
        Ok(())
    }

    /// Pay the winner. Permissionless: anyone can crank it, money only goes
    /// to the wallet that bought the winning ticket.
    pub fn claim(ctx: Context<Claim>) -> Result<()> {
        let round = &mut ctx.accounts.round;
        require!(round.status == RoundStatus::Drawn as u8, HashpotError::NotDrawn);
        let e = &ctx.accounts.entry;
        let w = round.winning_ticket;
        require!(w >= e.first_ticket && w < e.first_ticket + e.count, HashpotError::NotWinner);
        move_lamports(&round.to_account_info(), &ctx.accounts.buyer.to_account_info(), round.payout)?;
        round.status = RoundStatus::Paid as u8;
        ctx.accounts.config.total_paid += round.payout;
        emit!(WinnerPaid { target_height: round.target_height, winner: e.buyer, amount: round.payout });
        Ok(())
    }

    /// Safety valve: if a round was never drawn before its block fell out of
    /// the relay's memory, open refunds.
    pub fn expire(ctx: Context<Expire>) -> Result<()> {
        let round = &mut ctx.accounts.round;
        require!(round.status == RoundStatus::Open as u8, HashpotError::RoundNotOpen);
        {
            let relay = ctx.accounts.relay.load()?;
            require!(relay.tip_height > round.target_height, HashpotError::NotExpired);
            require!(relay.get(round.target_height).is_none(), HashpotError::NotExpired);
        }
        let seed = round.seed;
        if seed > 0 {
            move_lamports(&round.to_account_info(), &ctx.accounts.rollover.to_account_info(), seed)?;
        }
        round.status = RoundStatus::Refunding as u8;
        Ok(())
    }

    /// Get your money back from an expired round (closes the entry too).
    pub fn refund(ctx: Context<Refund>) -> Result<()> {
        let round = &ctx.accounts.round;
        require!(round.status == RoundStatus::Refunding as u8, HashpotError::NotRefunding);
        let amount = ctx.accounts.entry.count * round.ticket_price;
        move_lamports(&round.to_account_info(), &ctx.accounts.buyer.to_account_info(), amount)?;
        Ok(())
    }

    /// Close a settled, non-winning (or already paid) entry and get its rent back.
    pub fn close_entry(ctx: Context<CloseEntry>) -> Result<()> {
        let round = &ctx.accounts.round;
        let e = &ctx.accounts.entry;
        let holds_winner = round.winning_ticket >= e.first_ticket && round.winning_ticket < e.first_ticket + e.count;
        let ok = round.status == RoundStatus::Paid as u8
            || round.status == RoundStatus::Empty as u8
            || (round.status == RoundStatus::Drawn as u8 && !holds_winner);
        require!(ok, HashpotError::EntryStillLive);
        Ok(())
    }

    /// Admin moves SOL out of the burn vault (for $HASH buyback-and-burn)
    /// or the treasury. Rollover funds can only ever seed future rounds.
    pub fn sweep(ctx: Context<Sweep>, amount: u64) -> Result<()> {
        let from = ctx.accounts.vault.to_account_info();
        require!(amount <= spare_lamports(&from)?, HashpotError::InsufficientFunds);
        move_lamports(&from, &ctx.accounts.destination.to_account_info(), amount)
    }
}

// ---------------------------------------------------------------- accounts

#[zero_copy]
#[derive(Default, Debug)]
pub struct StoredBlock {
    pub hash: [u8; 32],
    pub chainwork: [u8; 16],
    pub height: u32,
    pub time: u32,
    pub bits: u32,
    pub period_start: u32,
}

/// The Bitcoin light client. Zero-copy so ~9 KB isn't deserialized every call.
#[account(zero_copy)]
pub struct Relay {
    pub tip_height: u32,
    pub checkpoint_height: u32,
    pub headers_accepted: u64,
    pub last_update_ts: i64,
    pub reorgs: u64,
    pub blocks: [StoredBlock; RING],
}

impl Relay {
    /// Verify and store a batch of headers. Extends the tip, or switches to a
    /// heavier branch forking from a block we still remember. Returns
    /// (old tip, new tip, whether it was a reorg). On error the caller's
    /// transaction fails, so nothing is half-written.
    pub fn apply_headers(
        &mut self,
        params: &Params,
        headers: &[[u8; HEADER_LEN]],
        now: i64,
    ) -> core::result::Result<(BlockMeta, BlockMeta, bool), HashpotError> {
        let old_tip = self.get(self.tip_height).ok_or(HashpotError::RelayCorrupt)?;
        let first_prev = btc::Header::parse(&headers[0]).prev;
        let mut parent = if first_prev == old_tip.hash {
            old_tip
        } else {
            self.find(&first_prev).ok_or(HashpotError::UnknownParent)?
        };
        let forked = parent.height < old_tip.height;
        // Walk the tip forward header by header. On a fork this first rewinds
        // to the fork point; if the new branch ends up lighter we bail out.
        self.tip_height = parent.height;
        for raw in headers.iter() {
            let meta = btc::verify_child(&*self, params, &parent, raw, now).map_err(btc_err)?;
            self.put(&meta);
            self.tip_height = meta.height;
            parent = meta;
        }
        // Heaviest chain wins. An extension always adds work; a fork must
        // beat the branch it replaces.
        if parent.chainwork <= old_tip.chainwork {
            return Err(HashpotError::NotHeavier);
        }
        self.headers_accepted += headers.len() as u64;
        self.last_update_ts = now;
        if forked {
            self.reorgs += 1;
        }
        Ok((old_tip, parent, forked))
    }

    pub fn put(&mut self, m: &BlockMeta) {
        self.blocks[m.height as usize % RING] = StoredBlock {
            hash: m.hash,
            chainwork: m.chainwork.to_le_bytes(),
            height: m.height,
            time: m.time,
            bits: m.bits,
            period_start: m.period_start,
        };
    }

    /// Find a remembered block on the current branch by hash.
    pub fn find(&self, hash: &[u8; 32]) -> Option<BlockMeta> {
        self.blocks
            .iter()
            .find(|b| &b.hash == hash)
            .and_then(|b| self.get(b.height))
            .filter(|m| &m.hash == hash)
    }
}

impl BlockStore for Relay {
    fn get(&self, height: u32) -> Option<BlockMeta> {
        // Only blocks on the current branch: at or below the tip, still in
        // the ring, and not older than the checkpoint.
        if height > self.tip_height || height < self.checkpoint_height {
            return None;
        }
        let b = &self.blocks[height as usize % RING];
        if b.height != height || b.hash == [0u8; 32] {
            return None;
        }
        if self.tip_height >= height + RING as u32 {
            return None;
        }
        Some(BlockMeta {
            hash: b.hash,
            chainwork: u128::from_le_bytes(b.chainwork),
            height: b.height,
            time: b.time,
            bits: b.bits,
            period_start: b.period_start,
        })
    }
}

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub admin: Pubkey,
    pub ticket_price: u64,
    pub max_pot: u64,
    pub seed_max: u64,
    pub sales_close_blocks: u32,
    pub confirmations: u32,
    pub max_sale_secs: i64,
    pub max_tip_age_secs: i64,
    pub winner_bps: u16,
    pub burn_bps: u16,
    pub rollover_bps: u16,
    pub treasury_bps: u16,
    pub relayer_tip: u64,
    pub draw_tip: u64,
    pub paused: bool,
    pub bump: u8,
    pub rounds_opened: u64,
    pub total_paid: u64,
}

#[account]
#[derive(InitSpace)]
pub struct Vault {
    pub bump: u8,
}

#[repr(u8)]
pub enum RoundStatus {
    Open = 0,
    Drawn = 1,
    Paid = 2,
    Empty = 3,
    Refunding = 4,
}

#[account]
#[derive(InitSpace)]
pub struct Round {
    pub target_height: u32,
    pub opened_at: i64,
    pub sales_close_ts: i64,
    pub ticket_price: u64,
    pub max_pot: u64,
    pub tickets: u64,
    pub entries: u32,
    pub seed: u64,
    pub pot: u64,
    pub status: u8,
    pub winning_ticket: u64,
    pub block_hash: [u8; 32],
    pub payout: u64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct Entry {
    pub round: Pubkey,
    pub buyer: Pubkey,
    pub index: u32,
    pub first_ticket: u64,
    pub count: u64,
    pub bump: u8,
}

#[account]
#[derive(InitSpace)]
pub struct RelayerStats {
    pub relayer: Pubkey,
    pub headers: u64,
    pub tips_earned: u64,
    pub bump: u8,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct InitParams {
    pub ticket_price: u64,
    pub max_pot: u64,
    pub seed_max: u64,
    pub sales_close_blocks: u32,
    pub confirmations: u32,
    pub max_sale_secs: i64,
    pub max_tip_age_secs: i64,
    pub winner_bps: u16,
    pub burn_bps: u16,
    pub rollover_bps: u16,
    pub treasury_bps: u16,
    pub relayer_tip: u64,
    pub draw_tip: u64,
    pub checkpoint_header: [u8; HEADER_LEN],
    pub checkpoint_height: u32,
    pub checkpoint_period_start: u32,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct ConfigUpdate {
    pub ticket_price: u64,
    pub max_pot: u64,
    pub seed_max: u64,
    pub sales_close_blocks: u32,
    pub max_sale_secs: i64,
    pub max_tip_age_secs: i64,
    pub winner_bps: u16,
    pub burn_bps: u16,
    pub rollover_bps: u16,
    pub treasury_bps: u16,
    pub relayer_tip: u64,
    pub draw_tip: u64,
    pub paused: bool,
}

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(init, payer = admin, space = 8 + Config::INIT_SPACE, seeds = [SEED_CONFIG], bump)]
    pub config: Account<'info, Config>,
    #[account(init, payer = admin, space = 8 + std::mem::size_of::<Relay>(), seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(init, payer = admin, space = 8 + Vault::INIT_SPACE, seeds = [SEED_TREASURY], bump)]
    pub treasury: Account<'info, Vault>,
    #[account(init, payer = admin, space = 8 + Vault::INIT_SPACE, seeds = [SEED_BURN], bump)]
    pub burn_vault: Account<'info, Vault>,
    #[account(init, payer = admin, space = 8 + Vault::INIT_SPACE, seeds = [SEED_ROLLOVER], bump)]
    pub rollover: Account<'info, Vault>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AdminOnly<'info> {
    pub admin: Signer<'info>,
    #[account(mut, seeds = [SEED_CONFIG], bump = config.bump, has_one = admin)]
    pub config: Account<'info, Config>,
}

#[derive(Accounts)]
pub struct SubmitHeaders<'info> {
    #[account(mut)]
    pub relayer: Signer<'info>,
    #[account(seeds = [SEED_CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(mut, seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(mut, seeds = [SEED_TREASURY], bump = treasury.bump)]
    pub treasury: Account<'info, Vault>,
    #[account(init_if_needed, payer = relayer, space = 8 + RelayerStats::INIT_SPACE,
              seeds = [SEED_RELAYER, relayer.key().as_ref()], bump)]
    pub relayer_stats: Account<'info, RelayerStats>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[instruction(target_height: u32)]
pub struct OpenRound<'info> {
    #[account(mut)]
    pub opener: Signer<'info>,
    #[account(mut, seeds = [SEED_CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(mut, seeds = [SEED_ROLLOVER], bump = rollover.bump)]
    pub rollover: Account<'info, Vault>,
    #[account(init, payer = opener, space = 8 + Round::INIT_SPACE,
              seeds = [SEED_ROUND, &target_height.to_le_bytes()], bump)]
    pub round: Account<'info, Round>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct BuyTickets<'info> {
    #[account(mut)]
    pub buyer: Signer<'info>,
    #[account(seeds = [SEED_CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(mut, seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(init, payer = buyer, space = 8 + Entry::INIT_SPACE,
              seeds = [SEED_ENTRY, round.key().as_ref(), &round.entries.to_le_bytes()], bump)]
    pub entry: Account<'info, Entry>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Draw<'info> {
    #[account(mut)]
    pub caller: Signer<'info>,
    #[account(seeds = [SEED_CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(mut, seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(mut, seeds = [SEED_TREASURY], bump = treasury.bump)]
    pub treasury: Account<'info, Vault>,
    #[account(mut, seeds = [SEED_BURN], bump = burn_vault.bump)]
    pub burn_vault: Account<'info, Vault>,
    #[account(mut, seeds = [SEED_ROLLOVER], bump = rollover.bump)]
    pub rollover: Account<'info, Vault>,
}

#[derive(Accounts)]
pub struct Claim<'info> {
    #[account(mut, seeds = [SEED_CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(mut, seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(has_one = round, has_one = buyer)]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal entry.buyer (enforced by has_one); only receives lamports.
    #[account(mut)]
    pub buyer: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Expire<'info> {
    #[account(seeds = [SEED_RELAY], bump)]
    pub relay: AccountLoader<'info, Relay>,
    #[account(mut, seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(mut, seeds = [SEED_ROLLOVER], bump = rollover.bump)]
    pub rollover: Account<'info, Vault>,
}

#[derive(Accounts)]
pub struct Refund<'info> {
    #[account(mut, seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(mut, has_one = round, has_one = buyer, close = buyer)]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal entry.buyer (enforced by has_one); only receives lamports.
    #[account(mut)]
    pub buyer: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct CloseEntry<'info> {
    #[account(seeds = [SEED_ROUND, &round.target_height.to_le_bytes()], bump = round.bump)]
    pub round: Account<'info, Round>,
    #[account(mut, has_one = round, has_one = buyer, close = buyer)]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal entry.buyer (enforced by has_one); only receives lamports.
    #[account(mut)]
    pub buyer: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Sweep<'info> {
    pub admin: Signer<'info>,
    #[account(seeds = [SEED_CONFIG], bump = config.bump, has_one = admin)]
    pub config: Account<'info, Config>,
    /// Treasury or burn vault only (rollover can't be swept).
    #[account(mut, constraint = vault.key() == treasury_pda() || vault.key() == burn_pda() @ HashpotError::BadVault)]
    pub vault: Account<'info, Vault>,
    /// CHECK: any destination chosen by the admin multisig.
    #[account(mut)]
    pub destination: UncheckedAccount<'info>,
}

fn treasury_pda() -> Pubkey {
    Pubkey::find_program_address(&[SEED_TREASURY], &crate::ID).0
}
fn burn_pda() -> Pubkey {
    Pubkey::find_program_address(&[SEED_BURN], &crate::ID).0
}

// ------------------------------------------------------------------ events

#[event]
pub struct HeadersAccepted {
    pub relayer: Pubkey,
    pub new_tip_height: u32,
    pub new_tip_hash: [u8; 32],
    pub count: u32,
    pub reorg: bool,
    pub tip_paid: u64,
}

#[event]
pub struct RoundOpened {
    pub target_height: u32,
    pub seed: u64,
    pub ticket_price: u64,
}

#[event]
pub struct TicketsBought {
    pub target_height: u32,
    pub buyer: Pubkey,
    pub first_ticket: u64,
    pub count: u64,
}

#[event]
pub struct RoundDrawn {
    pub target_height: u32,
    pub block_hash: [u8; 32],
    pub tickets: u64,
    pub winning_ticket: u64,
    pub payout: u64,
}

#[event]
pub struct WinnerPaid {
    pub target_height: u32,
    pub winner: Pubkey,
    pub amount: u64,
}

// ------------------------------------------------------------------ errors

#[error_code]
#[derive(PartialEq, Eq)]
pub enum HashpotError {
    #[msg("Invalid configuration")]
    BadConfig,
    #[msg("Fee split must add up to 100%")]
    BadSplit,
    #[msg("Submit between 1 and 10 headers")]
    BadHeaderCount,
    #[msg("Header does not link to its parent")]
    BadPrevHash,
    #[msg("Wrong difficulty bits for this height")]
    BadBits,
    #[msg("Invalid difficulty target")]
    BadTarget,
    #[msg("Block hash does not meet the proof-of-work target")]
    InsufficientWork,
    #[msg("Header timestamp is not after the median of the last 11 blocks")]
    TimeTooOld,
    #[msg("Header timestamp is too far in the future")]
    TimeTooNew,
    #[msg("Parent block is not known to the relay")]
    UnknownParent,
    #[msg("Competing branch has less total work")]
    NotHeavier,
    #[msg("Relay storage is inconsistent")]
    RelayCorrupt,
    #[msg("HASHPOT is paused")]
    Paused,
    #[msg("Relay is stale: no recent Bitcoin block relayed, sales paused")]
    RelayStale,
    #[msg("Target block is too close: sales would already be closed")]
    TooLate,
    #[msg("Target block is too far ahead")]
    TooFarAhead,
    #[msg("Ticket count must be positive")]
    BadTicketCount,
    #[msg("Round is not open")]
    RoundNotOpen,
    #[msg("Ticket sales for this round are closed")]
    SalesClosed,
    #[msg("Round is sold out: the pot is at its safety cap")]
    SoldOut,
    #[msg("Math overflow")]
    MathOverflow,
    #[msg("Target block does not have enough confirmations yet")]
    NotEnoughConfirmations,
    #[msg("Target block hash is not in the relay")]
    HashUnavailable,
    #[msg("Round has not been drawn")]
    NotDrawn,
    #[msg("This entry does not hold the winning ticket")]
    NotWinner,
    #[msg("Round has not expired")]
    NotExpired,
    #[msg("Round is not refunding")]
    NotRefunding,
    #[msg("Entry still holds an unpaid winning ticket or the round is live")]
    EntryStillLive,
    #[msg("Not enough spare lamports")]
    InsufficientFunds,
    #[msg("Only the treasury or burn vault can be swept")]
    BadVault,
}

fn btc_err(e: BtcError) -> HashpotError {
    match e {
        BtcError::BadPrevHash => HashpotError::BadPrevHash,
        BtcError::BadBits => HashpotError::BadBits,
        BtcError::BadTarget => HashpotError::BadTarget,
        BtcError::InsufficientWork => HashpotError::InsufficientWork,
        BtcError::TimeTooOld => HashpotError::TimeTooOld,
        BtcError::TimeTooNew => HashpotError::TimeTooNew,
        BtcError::UnknownParent => HashpotError::UnknownParent,
    }
}

// ----------------------------------------------------------------- helpers

/// The relay tip height, but only if the tip block is recent. If every relayer
/// goes quiet, the newest known block gets old and sales pause by themselves,
/// so a lagging relay can't leave the door open after the winning block exists.
fn fresh_tip(relay: &AccountLoader<Relay>, cfg: &Config, now: i64) -> Result<u32> {
    let r = relay.load()?;
    let tip = r.get(r.tip_height).ok_or(HashpotError::RelayCorrupt)?;
    require!(now - (tip.time as i64) <= cfg.max_tip_age_secs, HashpotError::RelayStale);
    Ok(tip.height)
}

fn validate_split(w: u16, b: u16, r: u16, t: u16) -> Result<()> {
    require!(w as u64 + b as u64 + r as u64 + t as u64 == BPS, HashpotError::BadSplit);
    // The winner must get the lion's share; protocol take is capped at 20%.
    require!(w as u64 >= 8_000, HashpotError::BadSplit);
    Ok(())
}

fn bps(amount: u64, b: u16) -> u64 {
    ((amount as u128) * (b as u128) / BPS as u128) as u64
}

/// Lamports above the rent-exempt minimum.
fn spare_lamports(ai: &AccountInfo) -> Result<u64> {
    let min = Rent::get()?.minimum_balance(ai.data_len());
    Ok(ai.lamports().saturating_sub(min))
}

fn move_lamports(from: &AccountInfo, to: &AccountInfo, amount: u64) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let mut f = from.try_borrow_mut_lamports()?;
    **f = f.checked_sub(amount).ok_or(HashpotError::InsufficientFunds)?;
    let mut t = to.try_borrow_mut_lamports()?;
    **t = t.checked_add(amount).ok_or(HashpotError::MathOverflow)?;
    Ok(())
}
