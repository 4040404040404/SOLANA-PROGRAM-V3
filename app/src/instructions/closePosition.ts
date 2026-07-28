import {
  Connection,
  PublicKey,
  TransactionInstruction,
} from "@solana/web3.js";
import {
  getAssociatedTokenAddressSync,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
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
  findPoolStatePda,
  findLiquidityPoolPda,
  findVaultAuthorityPda,
} from "../utils/pdas";
import { Position } from "../types";

export interface ClosePositionTxParams {
  program:          Program<any>;
  connection:       Connection;
  pythReceiver:     PythSolanaReceiver;
  pythClient:       PythClient;
  wallet:           { publicKey: PublicKey };
  position:         Position;
  positionPda:      PublicKey;
  collateralMint:   PublicKey;
  targetMint:       PublicKey;
  collateralFeedId: string;
  slippageBps:      number;
  jupiterApiKey:    string;
  feeRecipient:     PublicKey;
  priorityFeeMicroLamports?: number;
}

/**
 * Build and send the close position transaction.
 *
 * Transaction composition:
 *   ix0-1: Compute budget
 *   ix2:   Post Pyth price update
 *   ix3:   Jupiter swap (target → collateral) — sends proceeds to liquidity pool
 *   ix4:   close_position — repays borrow, sends net to user, closes position PDA
 */
export async function buildClosePositionTx(
  params: ClosePositionTxParams
): Promise<string[]> {
  const {
    program,
    connection,
    pythReceiver,
    pythClient,
    wallet,
    position,
    positionPda,
    collateralMint,
    targetMint,
    collateralFeedId,
    slippageBps,
    jupiterApiKey,
    feeRecipient,
    priorityFeeMicroLamports = 50_000,
  } = params;

  const programId = program.programId;
  const user      = wallet.publicKey;

  const [protocolConfig] = findProtocolConfigPda(programId);
  const [poolState]      = findPoolStatePda(collateralMint, programId);
  const [liquidityPool]  = findLiquidityPoolPda(collateralMint, programId);
  const [vaultAuthority] = findVaultAuthorityPda(programId);
  const [positionVault]  = findPositionVaultPda(user, targetMint, programId);

  const userCollateralAccount     = getAssociatedTokenAddressSync(collateralMint, user);
  const feeRecipientTokenAccount  = getAssociatedTokenAddressSync(collateralMint, feeRecipient);

  // ── 1. Jupiter quote: target → collateral ────────────────────────────────
  const targetAmount = BigInt(position.targetTokenAmount.toString());

  console.log(`Closing position. Swapping ${targetAmount} ${targetMint.toString()} → collateral`);

  const quote = await fetchJupiterQuote(
    targetMint,
    collateralMint,
    targetAmount,
    slippageBps,
    jupiterApiKey,
    64
  );

  const minimumCollateralOut = BigInt(quote.otherAmountThreshold);

  // Jupiter sends proceeds into the liquidity pool vault
  const swapIxs = await fetchJupiterSwapInstructions(
    quote,
    user,
    liquidityPool,   // destination = liquidity pool so close_position can account for it
    jupiterApiKey
  );

  const jupiterSwapIx = deserializeInstruction(swapIxs.swapInstruction);
  const setupIxs      = swapIxs.setupInstructions.map(deserializeInstruction);
  const cleanupIx     = swapIxs.cleanupInstruction
    ? deserializeInstruction(swapIxs.cleanupInstruction)
    : null;

  const altAccounts = await loadAddressLookupTables(
    connection,
    swapIxs.addressLookupTableAddresses
  );

  // ── 2. Fetch Pyth price proof ─────────────────────────────────────────────
  const { binaryData } = await pythClient.getLatestPriceUpdates([collateralFeedId]);

  // ── 3. close_position instruction ────────────────────────────────────────
  const closeIx: TransactionInstruction = await program.methods
    .closePosition({
      minimumCollateralOut: new BN(minimumCollateralOut.toString()),
    })
    .accountsStrict({
      protocolConfig,
      poolState,
      position:               positionPda,
      liquidityPool,
      userCollateralAccount,
      feeRecipientAccount:    feeRecipientTokenAccount,
      vaultAuthority,
      collateralMint,
      owner:                  user,
      user,
      tokenProgram:           TOKEN_PROGRAM_ID,
    })
    .instruction();

  // ── 4. Compose with Pyth tx builder ──────────────────────────────────────
  const txBuilder = pythReceiver.newTransactionBuilder({ closeUpdateAccounts: true });
  await txBuilder.addPostPriceUpdates(binaryData);

  await txBuilder.addPriceConsumerInstructions(async () => [
    ...setupIxs.map((ix) => ({ instruction: ix, signers: [] })),
    // Jupiter swap first — proceeds land in liquidityPool
    { instruction: jupiterSwapIx, signers: [] },
    ...(cleanupIx ? [{ instruction: cleanupIx, signers: [] }] : []),
    // Then close_position reads the updated pool balance
    { instruction: closeIx, signers: [] },
  ]);

  const versionedTxs = await txBuilder.buildVersionedTransactions({
    computeUnitPriceMicroLamports: priorityFeeMicroLamports,
    computeUnitLimitMultiple:      1.3,
    tightComputeBudget:            true,
    addressLookupTableAccounts:    altAccounts,
  } as any);

  const signatures: string[] = [];
  for (const { tx } of versionedTxs) {
    const sig = await connection.sendTransaction(tx, {
      skipPreflight: false,
      maxRetries:    3,
    });
    await connection.confirmTransaction(sig, "confirmed");
    signatures.push(sig);
    console.log(`✅ Close tx: ${sig}`);
  }

  return signatures;
}
