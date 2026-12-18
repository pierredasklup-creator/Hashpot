/**
 * End-to-end test on a local Solana validator, using REAL Bitcoin mainnet
 * headers (blocks 0..438). Covers: relaying through the relayer's own
 * submit function, PoW rejection, a full round (open, buy, sales close,
 * draw at 6 confirmations, claim), and the money flows.
 */
import * as anchor from "@coral-xyz/anchor";
import { Program, BN } from "@coral-xyz/anchor";
import { Keypair, LAMPORTS_PER_SOL, PublicKey, SystemProgram } from "@solana/web3.js";
import { expect } from "chai";
import * as fs from "fs";
import { createHash } from "crypto";
import { submitHeaders, readRelay } from "../relayer/relay";

const HEADERS = fs
  .readFileSync(__dirname + "/fixtures/mainnet_0_438.txt", "utf8")
  .trim()
  .split("\n")
  .map((h) => Buffer.from(h, "hex"));
const sha = (b: Buffer) => createHash("sha256").update(b).digest();
const explorerHash = (h: Buffer) => Buffer.from(sha(sha(h))).reverse().toString("hex");

const pda = (pid: PublicKey, ...seeds: (Buffer | Uint8Array)[]) =>
  PublicKey.findProgramAddressSync(seeds, pid)[0];
const u32 = (n: number) => {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
};

async function expectErr(p: Promise<any>, code: string) {
  try {
    await p;
  } catch (e: any) {
    const s = String(e?.error?.errorCode?.code ?? e?.message ?? e) + String(e?.logs ?? "");
    expect(s).to.contain(code);
    return;
  }
  throw new Error(`expected ${code}`);
}

describe("hashpot", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);
  const program: any = anchor.workspace.Hashpot;
  const pid = program.programId;
  const admin = provider.wallet as anchor.Wallet;
  const conn = provider.connection;

  const config = pda(pid, Buffer.from("config"));
  const treasury = pda(pid, Buffer.from("treasury"));
  const burn = pda(pid, Buffer.from("burn"));
  const rollover = pda(pid, Buffer.from("rollover"));

  const PRICE = 0.01 * LAMPORTS_PER_SOL;
  const TARGET = 20;
  const round = pda(pid, Buffer.from("round"), u32(TARGET));
  const buyers = [Keypair.generate(), Keypair.generate(), Keypair.generate()];
  const counts = [5, 3, 7];

  const relayTo = async (height: number) => {
    const { tip } = await readRelay(program);
    if (height > tip) await submitHeaders(program, HEADERS.slice(tip + 1, height + 1));
  };

  before(async () => {
    for (const b of buyers) {
      const sig = await conn.requestAirdrop(b.publicKey, 2 * LAMPORTS_PER_SOL);
      await conn.confirmTransaction(sig, "confirmed");
    }
  });

  it("initializes with the genesis block as checkpoint", async () => {
    const g = HEADERS[0];
    await program.methods
      .initialize({
        ticketPrice: new BN(PRICE),
        maxPot: new BN(3 * LAMPORTS_PER_SOL),
        seedMax: new BN(0),
        salesCloseBlocks: 3,
        confirmations: 6,
        maxSaleSecs: new BN(3600),
        maxTipAgeSecs: new BN(10_000_000_000), // fixture headers are from 2009
        winnerBps: 9000,
        burnBps: 500,
        rolloverBps: 300,
        treasuryBps: 200,
        relayerTip: new BN(5000),
        drawTip: new BN(10_000),
        checkpointHeader: Array.from(g),
        checkpointHeight: 0,
        checkpointPeriodStart: g.readUInt32LE(68),
      })
      .accounts({ admin: admin.publicKey })
      .rpc();
    // Fund the treasury so relayer tips can be paid.
    const tx = new anchor.web3.Transaction().add(
      SystemProgram.transfer({ fromPubkey: admin.publicKey, toPubkey: treasury, lamports: LAMPORTS_PER_SOL / 10 })
    );
    await provider.sendAndConfirm(tx);
    const { tip, hashAt } = await readRelay(program);
    expect(tip).to.eq(0);
    expect(hashAt(0)).to.eq("000000000019d6689c085ae165831e934ff763ae46a2a6c172b3f1b60a8ce26f");
  });

  it("rejects a header with broken proof-of-work", async () => {
    const bad = Buffer.from(HEADERS[1]);
    bad[79] ^= 1;
    await expectErr(submitHeaders(program, [bad]), "InsufficientWork");
  });

  it("rejects a header that skips a block", async () => {
    await expectErr(submitHeaders(program, [HEADERS[2]]), "UnknownParent");
  });

  it("relays 10 real headers in one transaction and pays the relayer", async () => {
    const before = await conn.getBalance(admin.publicKey);
    const [sig] = await submitHeaders(program, HEADERS.slice(1, 11));
    await conn.confirmTransaction(sig, "confirmed");
    const tx = await conn.getTransaction(sig, { commitment: "confirmed", maxSupportedTransactionVersion: 0 });
    console.log(`      compute units for 10 headers: ${tx!.meta!.computeUnitsConsumed}`);
    const { tip, hashAt } = await readRelay(program);
    expect(tip).to.eq(10);
    expect(hashAt(10)).to.eq(explorerHash(HEADERS[10]));
    const stats: any = await (program.account as any).relayerStats.fetch(pda(pid, Buffer.from("relayer"), admin.publicKey.toBuffer()));
    expect(stats.headers.toNumber()).to.eq(10);
    expect(stats.tipsEarned.toNumber()).to.eq(50_000);
    expect(before).to.be.greaterThan(0);
  });

  it("opens a round decided by block 20", async () => {
    await expectErr(program.methods.openRound(12).accounts({ opener: admin.publicKey }).rpc(), "TooLate");
    await program.methods.openRound(TARGET).accounts({ opener: admin.publicKey }).rpc();
    const r: any = await (program.account as any).round.fetch(round);
    expect(r.targetHeight).to.eq(TARGET);
    expect(r.status).to.eq(0);
  });

  const entryPda = (i: number) => pda(pid, Buffer.from("entry"), round.toBuffer(), u32(i));

  it("sells tickets as contiguous ranges", async () => {
    for (let i = 0; i < buyers.length; i++) {
      await program.methods
        .buyTickets(new BN(counts[i]))
        .accountsPartial({ buyer: buyers[i].publicKey, round, entry: entryPda(i) })
        .signers([buyers[i]])
        .rpc();
    }
    const r: any = await (program.account as any).round.fetch(round);
    expect(r.tickets.toNumber()).to.eq(15);
    expect(r.pot.toNumber()).to.eq(15 * PRICE);
    const e2: any = await (program.account as any).entry.fetch(entryPda(2));
    expect(e2.firstTicket.toNumber()).to.eq(8);
  });

  it("closes sales once block H-3 is relayed", async () => {
    await relayTo(TARGET - 3);
    await expectErr(
      program.methods
        .buyTickets(new BN(1))
        .accountsPartial({ buyer: buyers[0].publicKey, round, entry: entryPda(3) })
        .signers([buyers[0]])
        .rpc(),
      "SalesClosed"
    );
  });

  it("refuses to draw before 6 confirmations", async () => {
    await relayTo(TARGET + 4);
    await expectErr(program.methods.draw().accountsPartial({ caller: admin.publicKey, round }).rpc(), "NotEnoughConfirmations");
  });

  let winner = -1;
  it("draws: winning ticket = hash(block 20) mod 15", async () => {
    await relayTo(TARGET + 5);
    await program.methods.draw().accountsPartial({ caller: admin.publicKey, round }).rpc();
    const r: any = await (program.account as any).round.fetch(round);
    const hashHex = explorerHash(HEADERS[TARGET]);
    const expected = Number(BigInt("0x" + hashHex) % 15n);
    console.log(`      block 20 = ${hashHex}\n      ${hashHex.slice(0, 12)}… mod 15 = ${expected}`);
    expect(Buffer.from(r.blockHash).reverse().toString("hex")).to.eq(hashHex);
    expect(r.winningTicket.toNumber()).to.eq(expected);
    expect(r.payout.toNumber()).to.eq(Math.floor((15 * PRICE * 9000) / 10000));
    winner = expected;
  });

  it("pays the winner and only the winner", async () => {
    let first = 0;
    const idx = counts.findIndex((c) => {
      const hit = winner >= first && winner < first + c;
      if (!hit) first += c;
      return hit;
    });
    const loser = (idx + 1) % 3;
    await expectErr(
      program.methods.claim().accountsPartial({ round, entry: entryPda(loser), buyer: buyers[loser].publicKey }).rpc(),
      "NotWinner"
    );
    const before = await conn.getBalance(buyers[idx].publicKey);
    await program.methods.claim().accountsPartial({ round, entry: entryPda(idx), buyer: buyers[idx].publicKey }).rpc();
    const after = await conn.getBalance(buyers[idx].publicKey);
    expect(after - before).to.eq(Math.floor((15 * PRICE * 9000) / 10000));
    const r: any = await (program.account as any).round.fetch(round);
    expect(r.status).to.eq(2); // Paid
    // Losers can close their entry and get the rent back.
    await program.methods.closeEntry().accountsPartial({ round, entry: entryPda(loser), buyer: buyers[loser].publicKey }).rpc();
  });

  it("keeps relaying the rest of the real chain (to block 438)", async () => {
    await relayTo(438);
    const { tip, hashAt } = await readRelay(program);
    expect(tip).to.eq(438);
    expect(hashAt(438)).to.eq("0000000025c6b644f8add734be7e666fa4afa43ca0204d623a0c0b1fd2104c7a");
  });
});
