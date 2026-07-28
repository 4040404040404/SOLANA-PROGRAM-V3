import {
  ComputeBudgetProgram,
  Connection,
  PublicKey,
  TransactionInstruction,
  TransactionMessage,
  VersionedTransaction,
} from "@solana/web3.js";
import {
  getAssociatedTokenAddressSync,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import { Program, BN } from "@coral-xyz/anchor";
import {
  PythSolanaReceiver,
} from "@pythnetwork/pyth-solana-receiver";
import {
  fetchJupiterQuote,
  fetchJupiterSwapInstructions,
  deserializeInstruction,
  loadAddressLookupTables,
} from "../utils/jupiter";
import { PythClient, FEED_IDS } from "../utils/pyth";
import {
  findPositionPda,
  findPositionVaultPda,
  findProtocolConfigPda,
  findPoolStatePda,
  findLiquidityPoolPda,
  findVaultAuthorityPda,
} from "../utils/pdas";
import { OpenPositionParams } from "../types";

export interface OpenPositionTxParams {
  program:           Program<any>;
  connection:        Connection;
  pythReceiver:      PythSolanaReceiver;
  pythClient:        PythClient;
  wallet:            { publicKey: PublicKey };
  collateralMint:    PublicKey;
  targetMint:        PublicKey;
  collateralFeedId:  string;           // Pyth feed ID for collateral token
  targetFeedId:      string;           // Pyth feed ID for target token
  collateralDecimals: number;
  collateralAmount:  bigint;
  leverageBps:       number;
  slippageBps:       number;
  jupiterApiKey:     string;
  priorityFeeMicroLamports?: number;
}

/**
 * Build and send the full open position transaction.
 *
 * Transaction composition (Flash-Fill pattern):
 *   ix0: ComputeBudgetProgram.setComputeUnitLimit
 *   ix1: ComputeBudgetProgram.setComputeUnitPrice
 *   ix2: Post Pyth price update (Pyth receiver program)
 *   ix3: open_position (your program — deposits collateral + records state)
 *   ix4: Jupiter swap instruction (swaps collateral+borrow → target token)
 *   ix5: record_swap_output (your program — reads vault balance, finalizes)
 *   ix6: Close Pyth price update account (reclaim rent)
 */
export async function buildOpenPositionTx(
  params: OpenPositionTxParams
): Promise<{ signatures: string[]; positionPda: PublicKey }> {
  const {
    program,
    connection,
    pythReceiver,
    pythClient,
    wallet,
    collateralMint,
    targetMint,
    collateralFeedId,
    collateralDecimals,
    collateralAmount,
    leverageBps,
    slippageBps,
    jupiterApiKey,
    priorityFeeMicroLamports = 50_000,
  } = params;

  const programId = program.programId;
  const user      = wallet.publicKey;

  // ── 1. Derive all PDAs ───────────────────────────────────────────────────
  const [protocolConfig]  = findProtocolConfigPda(programId);
  const [poolState]       = findPoolStatePda(collateralMint, programId);
  const [liquidityPool]   = findLiquidityPoolPda(collateralMint, programId);
  const [vaultAuthority]  = findVaultAuthorityPda(programId);
  const [positionPda]     = findPositionPda(user, targetMint, programId);
  const [positionVault]   = findPositionVaultPda(user, targetMint, programId);

  const userCollateralAccount = getAssociatedTokenAddressSync(collateralMint, user);

  // ── 2. Calculate borrow amount and total swap input ──────────────────────
  const borrowAmount    = (collateralAmount * BigInt(leverageBps - 10_000)) / 10_000n;
  const totalSwapAmount = collateralAmount + borrowAmount;

  console.log(`Collateral: ${collateralAmount}`);
  console.log(`Borrow:     ${borrowAmount}`);
  console.log(`Total swap: ${totalSwapAmount}`);

  // ── 3. Fetch Jupiter quote ────────────────────────────────────────────────
  console.log("Fetching Jupiter quote...");
  const quote = await fetchJupiterQuote(
    collateralMint,
    targetMint,
    totalSwapAmount,
    slippageBps,
    jupiterApiKey,
    64
  );

  const minimumAmountOut = BigInt(quote.otherAmountThreshold);
  console.log(`Expected out: ${quote.outAmount} | Min out: ${quote.otherAmountThreshold}`);

  // ── 4. Fetch Jupiter swap instructions ───────────────────────────────────
  console.log("Fetching Jupiter swap instructions...");
  const swapIxs = await fetchJupiterSwapInstructions(
    quote,
    user,
    positionVault,    // Jupiter sends target tokens directly to position vault
    jupiterApiKey
  );

  const jupiterSwapIx = deserializeInstruction(swapIxs.swapInstruction);
  const setupIxs      = swapIxs.setupInstructions.map(deserializeInstruction);
  const cleanupIx     = swapIxs.cleanupInstruction
    ? deserializeInstruction(swapIxs.cleanupInstruction)
    : null;

  // ── 5. Load ALTs for versioned transaction ────────────────────────────────
  const altAccounts = await loadAddressLookupTables(
    connection,
    swapIxs.addressLookupTableAddresses
  );

  // ── 6. Fetch Pyth price proof from Hermes ────────────────────────────────
  console.log("Fetching Pyth price updates...");
  const { binaryData: pythBinaryData } = await pythClient.getLatestPriceUpdates([
    collateralFeedId,
  ]);

  // ── 7. Build open_position instruction ───────────────────────────────────
  const openPositionIx: TransactionInstruction = await program.methods
    .openPosition({
      collateralAmount: new BN(collateralAmount.toString()),
      leverageBps,
      collateralFeedId: collateralFeedId.replace("0x", ""),
      collateralDecimals,
    })
    .accountsStrict({
      protocolConfig,
      poolState,
      position:              positionPda,
      positionVault,
      userCollateralAccount,
      liquidityPool,
      vaultAuthority,
      collateralMint,
      targetMint,
      priceUpdate:           PublicKey.default, // filled by Pyth tx builder
      user,
      systemProgram:         anchor_web3_system_program(),
      tokenProgram:          TOKEN_PROGRAM_ID,
      rent:                  anchor_web3_rent_sysvar(),
    })
    .instruction();

  // ── 8. Build record_swap_output instruction ───────────────────────────────
  const recordSwapIx: TransactionInstruction = await program.methods
    .recordSwapOutput(new BN(minimumAmountOut.toString()))
    .accountsStrict({
      position:       positionPda,
      positionVault,
      vaultAuthority,
      owner:          user,
      user,
    })
    .instruction();

  // ── 9. Compose full transaction with Pyth tx builder ─────────────────────
  console.log("Building versioned transaction...");
  const txBuilder = pythReceiver.newTransactionBuilder({
    closeUpdateAccounts: true,
  });

  await txBuilder.addPostPriceUpdates(pythBinaryData);

  await txBuilder.addPriceConsumerInstructions(
    async (getPriceUpdateAccount) => {
      const priceUpdatePda = getPriceUpdateAccount(
        collateralFeedId.replace("0x", "")
      );

      // Patch in the real priceUpdate account
      const patchedOpenIx = patchAccount(
        openPositionIx,
        "priceUpdate",
        priceUpdatePda
      );

      return [
        // ATA setup if needed
        ...setupIxs.map((ix) => ({ instruction: ix, signers: [] })),
        // open_position (deposits collateral + borrow issuance)
        { instruction: patchedOpenIx, signers: [] },
        // Jupiter swap (target tokens land in positionVault)
        { instruction: jupiterSwapIx, signers: [] },
        // record_swap_output (reads vault balance, finalizes position)
        { instruction: recordSwapIx, signers: [] },
        // cleanup (unwrap wSOL if needed)
        ...(cleanupIx ? [{ instruction: cleanupIx, signers: [] }] : []),
      ];
    }
  );

  const versionedTxs = await txBuilder.buildVersionedTransactions({
    computeUnitPriceMicroLamports: priorityFeeMicroLamports,
    computeUnitLimitMultiple:      1.3,
    tightComputeBudget:            true,
    jitoTipLamports:               0,
    addressLookupTableAccounts:    altAccounts,
  } as any);

  // ── 10. Send all transactions ─────────────────────────────────────────────
  const signatures: string[] = [];
  for (const { tx } of versionedTxs) {
    const sig = await connection.sendTransaction(tx, {
      skipPreflight:       false,
      maxRetries:          3,
      preflightCommitment: "confirmed",
    });
    await connection.confirmTransaction(sig, "confirmed");
    signatures.push(sig);
    console.log(`✅ Tx confirmed: ${sig}`);
  }

  console.log(`Position opened at PDA: ${positionPda.toString()}`);
  return { signatures, positionPda };
}

// ── Helpers ─────────────────────────────────────────────────────────────────

/** Replace a named account in a TransactionInstruction's keys array. */
function patchAccount(
  ix: TransactionInstruction,
  _name: string,
  newPubkey: PublicKey
): TransactionInstruction {
  // Find and replace PublicKey.default placeholder
  const keys = ix.keys.map((k) =>
    k.pubkey.equals(PublicKey.default) ? { ...k, pubkey: newPubkey } : k
  );
  return new TransactionInstruction({
    programId: ix.programId,
    keys,
    data: ix.data,
  });
}

function anchor_web3_system_program(): PublicKey {
  return new PublicKey("11111111111111111111111111111111");
}

function anchor_web3_rent_sysvar(): PublicKey {
  return new PublicKey("SysvarRent111111111111111111111111111111111");
}
