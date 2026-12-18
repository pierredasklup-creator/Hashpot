/**
 * HASHPOT relayer: copies Bitcoin block headers onto Solana.
 *
 * Every few seconds it asks a public Bitcoin API for the newest blocks,
 * compares them with what the HASHPOT program already knows, and submits
 * the missing 80-byte headers (up to 10 per transaction). The program checks
 * proof-of-work itself, so this script needs no trust: a relayer can only
 * be slow, never wrong. It earns a small SOL tip per new block it posts first.
 *
 * Usage:
 *   npx ts-node relayer/relay.ts --rpc https://api.devnet.solana.com \
 *     --keypair ~/.config/solana/id.json [--api https://mempool.space/api] [--once]
 */
import * as anchor from "@coral-xyz/anchor";
import { Connection, Keypair, PublicKey, ComputeBudgetProgram } from "@solana/web3.js";
import * as fs from "fs";
import * as os from "os";
import idl from "./hashpot.json"; // copy of target/idl/hashpot.json

export const MAX_PER_TX = 10;
export const RING = 144;

export function relayPda(programId: PublicKey) {
  return PublicKey.findProgramAddressSync([Buffer.from("relay")], programId)[0];
}

/** Read the light client's tip and the hash it stores for a given height. */
export async function readRelay(program: anchor.Program<any>) {
  const relay: any = await (program.account as any).relay.fetch(relayPda(program.programId));
  const tip: number = relay.tipHeight;
  const hashAt = (h: number): string | null => {
    const b = relay.blocks[h % RING];
    if (b.height !== h || h > tip || tip - h >= RING) return null;
    return Buffer.from(b.hash).reverse().toString("hex"); // explorer byte order
  };
  return { tip, hashAt };
}

/** Submit raw headers (consecutive, oldest first) in batches. Returns tx signatures. */
export async function submitHeaders(program: anchor.Program<any>, headers: Buffer[]): Promise<string[]> {
  const sigs: string[] = [];
  for (let i = 0; i < headers.length; i += MAX_PER_TX) {
    const batch = headers.slice(i, i + MAX_PER_TX).map((h) => Array.from(h));
    const sig = await (program as any).methods
      .submitHeaders(batch)
      .accounts({ relayer: (program.provider as anchor.AnchorProvider).wallet.publicKey })
      .preInstructions([ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 })])
      .rpc();
    sigs.push(sig);
  }
  return sigs;
}

// ---------------------------------------------------------------- Bitcoin API

async function get(url: string): Promise<string> {
  for (let attempt = 0; attempt < 4; attempt++) {
    const r = await fetch(url);
    if (r.ok) return (await r.text()).trim();
    await new Promise((s) => setTimeout(s, 1000 * 2 ** attempt));
  }
  throw new Error(`GET ${url} failed`);
}
const btcTip = (api: string) => get(`${api}/blocks/tip/height`).then(Number);
const btcHashAt = (api: string, h: number) => get(`${api}/block-height/${h}`);
const btcHeader = (api: string, hash: string) => get(`${api}/block/${hash}/header`).then((x) => Buffer.from(x, "hex"));

/** One relay pass: find where Solana and Bitcoin agree, submit everything after. */
export async function relayOnce(program: anchor.Program<any>, api: string, log = console.log) {
  const { tip, hashAt } = await readRelay(program);
  const target = await btcTip(api);
  if (target <= tip) {
    // Same height: still check for a same-height reorg.
    if ((await btcHashAt(api, tip)) === hashAt(tip)) return 0;
  }
  // Walk back until our stored hash matches Bitcoin's (handles reorgs).
  let fork = tip;
  while (fork > tip - RING + 1) {
    const ours = hashAt(fork);
    if (ours && ours === (await btcHashAt(api, fork))) break;
    fork--;
  }
  const want = Math.min(target, fork + 50); // catch up in chunks
  const headers: Buffer[] = [];
  for (let h = fork + 1; h <= want; h++) headers.push(await btcHeader(api, await btcHashAt(api, h)));
  if (!headers.length) return 0;
  const sigs = await submitHeaders(program, headers);
  log(`relayed ${fork + 1}..${want}${fork < tip ? ` (reorg from ${fork})` : ""} in ${sigs.length} tx`);
  return headers.length;
}

function arg(name: string, dflt?: string) {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : dflt;
}

async function main() {
  const rpc = arg("rpc", "http://127.0.0.1:8899")!;
  const api = arg("api", "https://mempool.space/api")!;
  const kp = arg("keypair", `${os.homedir()}/.config/solana/id.json`)!.replace(/^~/, os.homedir());
  const wallet = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(fs.readFileSync(kp, "utf8"))));
  const provider = new anchor.AnchorProvider(new Connection(rpc, "confirmed"), new anchor.Wallet(wallet), {});
  const program = new anchor.Program(idl as anchor.Idl, provider);
  console.log(`HASHPOT relayer ${wallet.publicKey.toBase58()} -> ${rpc}`);
  do {
    try {
      await relayOnce(program, api);
    } catch (e: any) {
      console.error("relay pass failed:", e.message ?? e);
    }
    if (process.argv.includes("--once")) break;
    await new Promise((s) => setTimeout(s, 15_000));
  } while (true);
}

if (require.main === module) main();
