import {
  Connection,
  PublicKey,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
  TransactionInstruction,
} from "@solana/web3.js";
import { getAssociatedTokenAddressSync, TOKEN_PROGRAM_ID } from "@solana/spl-token";
import { Program, BN } from "@coral-xyz/anchor";
import { PythSolanaReceiver } from "@pythnetwork/pyth-solana-receiver";
import {
  fetchJupiterQuote,
  fetchJupiterSwapInstructions,
  deserializeInstruction,
  loadAddressLookupTables,
} from "../utils/jupiter";
import { PythClient } from "../utils/pyth";
import {
  findPositionPda,
  findPositionVaultPda,
  findProtocolConfigPda,
  findVaultAuthorityPda,
} from "../utils/pdas";
import { Position } from "../types";

export const USDC_MINT = new PublicKey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

const SEED_SURPLUS_VAULT    = Buffer.from("surplus_vault");
const SEED_SURPLUS_VAULT_TA = Buffer.from("surplus_vault_ta");

export function findSurplusVaultPda(positionPda: PublicKey, programId: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync([SEED_SURPLUS_VAULT, positionPda.toBuffer()], programId);
}
export function findSurplusVaultTaPda(positionPda: PublicKey, programId: PublicKey): [PublicKey, number] {
  return PublicKey.findProgramAddressSync([SEED_SURPLUS_VAULT_TA, positionPda.toBuffer()], programId);
}

export async function initializeSurplusVault(
  program: Program<any>, owner: PublicKey, targetMint: PublicKey
): Promise<string> {
  const pid = program.programId;
  const [positionPda]        = findPositionPda(owner, targetMint, pid);
  const [protocolConfig]     = findProtocolConfigPda(pid);
  const [surplusVault]       = findSurplusVaultPda(positionPda, pid);
  const [surplusVaultUsdcTa] = findSurplusVaultTaPda(positionPda, pid);
  return program.methods.initializeSurplusVault()
    .accountsStrict({ protocolConfig, position: positionPda, surplusVault,
      surplusVaultUsdcTa, usdcMint: USDC_MINT, owner,
      systemProgram: SystemProgram.programId, tokenProgram: TOKEN_PROGRAM_ID,
      rent: SYSVAR_RENT_PUBKEY })
    .rpc({ commitment: "confirmed" });
}

export interface HarvestSurplusTxParams {
  program: Program<any>; connection: Connection;
  pythReceiver: PythSolanaReceiver; pythClient: PythClient;
  caller: { publicKey: PublicKey }; position: Position; positionPda: PublicKey;
  targetMint: PublicKey; targetFeedId: string; targetDecimals: number;
  slippageBps: number; jupiterApiKey: string; priorityFeeMicroLamports?: number;
}

export async function buildHarvestSurplusTx(p: HarvestSurplusTxParams): Promise<{ signatures: string[]; usdcHarvested: bigint }> {
  const { program, connection, pythReceiver, pythClient, caller, position,
          positionPda, targetMint, targetFeedId, targetDecimals,
          slippageBps, jupiterApiKey, priorityFeeMicroLamports = 100_000 } = p;

  const pid   = program.programId;
  const owner = position.owner;

  // ── Price & pre-check ──────────────────────────────────────────────────
  const { binaryData, parsed: prices } = await pythClient.getLatestPriceUpdates([targetFeedId]);
  const cp = prices.get(targetFeedId);
  if (!cp) throw new Error(`No price for ${targetFeedId}`);
  if (!PythClient.validateAge(cp, 30)) throw new Error("Stale Pyth price");
  if (!PythClient.validateConfidence(cp, 100)) throw new Error("Wide confidence interval");

  const targetAmt = BigInt(position.targetTokenAmount.toString());
  const borrow    = BigInt(position.borrowAmount.toString());
  const threshBps = BigInt(position.surplusThresholdBps);
  const bufBps    = BigInt(position.safetyBufferBps);

  const priceScaled = BigInt(Math.floor(PythClient.toUsdPrice(cp) * 1e6));
  const colValue    = (targetAmt * priceScaled) / BigInt(10 ** targetDecimals);

  if (colValue <= borrow) throw new Error("No surplus");

  const surplus   = colValue - borrow;
  const trigger   = (borrow * threshBps) / 10_000n;
  if (surplus <= trigger) throw new Error(`Surplus ${surplus} below threshold ${trigger}`);

  const reserve   = (borrow * bufBps) / 10_000n;
  if (surplus <= reserve) throw new Error("Surplus within safety reserve");

  const extractable        = surplus - reserve;
  const targetTokensToSwap = ((extractable * BigInt(10 ** targetDecimals)) / priceScaled * 98n) / 100n;
  if (targetTokensToSwap === 0n) throw new Error("Harvest amount rounds to zero");

  // ── PDAs ──────────────────────────────────────────────────────────────
  const [protocolConfig]      = findProtocolConfigPda(pid);
  const [vaultAuthority]      = findVaultAuthorityPda(pid);
  const [positionVault]       = findPositionVaultPda(owner, targetMint, pid);
  const [surplusVault]        = findSurplusVaultPda(positionPda, pid);
  const [surplusVaultUsdcTa]  = findSurplusVaultTaPda(positionPda, pid);
  const ownerUsdcTa           = getAssociatedTokenAddressSync(USDC_MINT, owner);

  // ── Jupiter: target → USDC ─────────────────────────────────────────────
  const quote = await fetchJupiterQuote(targetMint, USDC_MINT, targetTokensToSwap, slippageBps, jupiterApiKey);
  const minOut = BigInt(quote.otherAmountThreshold);

  const swapIxs   = await fetchJupiterSwapInstructions(quote, caller.publicKey, surplusVaultUsdcTa, jupiterApiKey);
  const jSwapIx   = deserializeInstruction(swapIxs.swapInstruction);
  const setupIxs  = swapIxs.setupInstructions.map(deserializeInstruction);
  const cleanupIx = swapIxs.cleanupInstruction ? deserializeInstruction(swapIxs.cleanupInstruction) : null;
  const alts      = await loadAddressLookupTables(connection, swapIxs.addressLookupTableAddresses);

  // ── harvest_surplus ix ─────────────────────────────────────────────────
  const harvestIx = await program.methods
    .harvestSurplus({
      targetFeedId:       targetFeedId.replace("0x",""),
      targetDecimals,
      minimumUsdcOut:     new BN(minOut.toString()),
      targetTokensToSwap: new BN(targetTokensToSwap.toString()),
    })
    .accountsStrict({
      protocolConfig, position: positionPda, surplusVault, surplusVaultUsdcTa,
      ownerUsdcTa, positionVault, vaultAuthority, usdcMint: USDC_MINT,
      priceUpdate: PublicKey.default, owner, caller: caller.publicKey,
      tokenProgram: TOKEN_PROGRAM_ID,
    })
    .instruction();

  // ── Pyth tx builder ────────────────────────────────────────────────────
  const txBuilder = pythReceiver.newTransactionBuilder({ closeUpdateAccounts: true });
  await txBuilder.addPostPriceUpdates(binaryData);
  await txBuilder.addPriceConsumerInstructions(async (getAcct) => {
    const pda = getAcct(targetFeedId.replace("0x",""));
    const patched = new TransactionInstruction({
      programId: harvestIx.programId,
      keys: harvestIx.keys.map((k: any) => k.pubkey.equals(PublicKey.default) ? {...k, pubkey: pda} : k),
      data: harvestIx.data,
    });
    return [
      ...setupIxs.map(ix => ({ instruction: ix, signers: [] })),
      { instruction: jSwapIx, signers: [] },
      ...(cleanupIx ? [{ instruction: cleanupIx, signers: [] }] : []),
      { instruction: patched, signers: [] },
    ];
  });

  const txs = await txBuilder.buildVersionedTransactions({
    computeUnitPriceMicroLamports: priorityFeeMicroLamports,
    computeUnitLimitMultiple: 1.3, addressLookupTableAccounts: alts,
  } as any);

  const sigs: string[] = [];
  for (const { tx } of txs) {
    const sig = await connection.sendTransaction(tx, { skipPreflight: false, maxRetries: 3 });
    await connection.confirmTransaction(sig, "confirmed");
    sigs.push(sig);
    console.log(`✅ Harvest tx: ${sig}`);
  }
  return { signatures: sigs, usdcHarvested: minOut };
}

export async function withdrawSurplus(
  program: Program<any>, caller: PublicKey, owner: PublicKey, targetMint: PublicKey
): Promise<string> {
  const pid = program.programId;
  const [pos]   = findPositionPda(owner, targetMint, pid);
  const [sv]    = findSurplusVaultPda(pos, pid);
  const [svTa]  = findSurplusVaultTaPda(pos, pid);
  const ownerTa = getAssociatedTokenAddressSync(USDC_MINT, owner);
  return program.methods.withdrawSurplus()
    .accountsStrict({ position: pos, surplusVault: sv, surplusVaultUsdcTa: svTa,
      ownerUsdcTa: ownerTa, positionTargetMint: targetMint,
      usdcMint: USDC_MINT, caller, tokenProgram: TOKEN_PROGRAM_ID })
    .rpc({ commitment: "confirmed" });
}
