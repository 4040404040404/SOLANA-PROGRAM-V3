/**
 * Keeper Bot — monitors all open positions and liquidates unhealthy ones.
 *
 * Architecture:
 *  - Polls all Position accounts every POLL_INTERVAL_MS
 *  - Streams real-time Pyth prices via Hermes SSE
 *  - On each price update, re-evaluates health factors
 *  - Liquidates positions with health_factor < 10_000 (100%)
 *
 * Usage:
 *   cp .env.example .env   # fill in your values
 *   ts-node app/scripts/keeper.ts
 */

import "dotenv/config";
import {
  Connection,
  Keypair,
  PublicKey,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
  TransactionInstruction,
} from "@solana/web3.js";
import {
  getAssociatedTokenAddressSync,
  TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import { AnchorProvider, Program, BN, Wallet } from "@coral-xyz/anchor";
import { PythSolanaReceiver } from "@pythnetwork/pyth-solana-receiver";
import fs from "fs";
import path from "path";
import {
  PythClient,
  FEED_IDS,
} from "../src/utils/pyth";
import {
  fetchJupiterQuote,
  fetchJupiterSwapInstructions,
  deserializeInstruction,
  loadAddressLookupTables,
} from "../src/utils/jupiter";
import {
  findPositionPda,
  findPositionVaultPda,
  findProtocolConfigPda,
  findPoolStatePda,
  findLiquidityPoolPda,
  findVaultAuthorityPda,
} from "../src/utils/pdas";
import { buildHarvestSurplusTx } from "../src/instructions/harvestSurplus";
import { LiquidationCandidate, PythPrice, Position } from "../src/types";

// ── Config from environment ──────────────────────────────────────────────────
const RPC_URL               = process.env.RPC_URL!;
const WALLET_PATH           = process.env.WALLET_PATH!;
const PROGRAM_ID            = new PublicKey(process.env.PROGRAM_ID!);
const COLLATERAL_MINT       = new PublicKey(process.env.COLLATERAL_MINT!);
const JUPITER_API_KEY       = process.env.JUPITER_API_KEY!;
const HERMES_URL            = process.env.HERMES_URL ?? "https://hermes.pyth.network";
const POLL_INTERVAL_MS      = parseInt(process.env.POLL_INTERVAL_MS ?? "10000");
const PRIORITY_FEE          = parseInt(process.env.PRIORITY_FEE_MICRO_LAMPORTS ?? "500000");
const SLIPPAGE_BPS          = parseInt(process.env.LIQUIDATION_SLIPPAGE_BPS ?? "100");

function loadWallet(): Keypair {
  const raw = JSON.parse(fs.readFileSync(WALLET_PATH, "utf-8"));
  return Keypair.fromSecretKey(Uint8Array.from(raw));
}

async function loadProgram(connection: Connection, keypair: Keypair): Promise<Program<any>> {
  const wallet   = new Wallet(keypair);
  const provider = new AnchorProvider(connection, wallet, { commitment: "confirmed" });
  const idlPath  = path.resolve(__dirname, "../../target/idl/leveraged_position.json");

  if (!fs.existsSync(idlPath)) {
    throw new Error(`IDL not found at ${idlPath}. Run 'anchor build' first.`);
  }

  const idl = JSON.parse(fs.readFileSync(idlPath, "utf-8"));
  return new Program(idl, PROGRAM_ID, provider);
}

// ── Health factor calculation (mirrors on-chain math.rs) ────────────────────
function calculateHealthFactor(
  position: Position,
  currentPrice: PythPrice,
  liquidationThresholdBps: number,
  targetDecimals: number
): bigint {
  if (position.borrowAmount.isZero()) return BigInt(Number.MAX_SAFE_INTEGER);

  const price     = currentPrice.price;
  const expo      = currentPrice.expo;
  const amount    = BigInt(position.targetTokenAmount.toString());
  const borrow    = BigInt(position.borrowAmount.toString());

  // Scale price to target_decimals
  const netExp = expo + targetDecimals;
  let priceScaled: bigint;
  if (netExp >= 0) {
    priceScaled = price * (10n ** BigInt(netExp));
  } else {
    priceScaled = price / (10n ** BigInt(-netExp));
  }

  const collateralValue = (amount * priceScaled) / (10n ** BigInt(targetDecimals));
  const requiredValue   = (borrow * BigInt(liquidationThresholdBps)) / 10_000n;

  if (requiredValue === 0n) return BigInt(Number.MAX_SAFE_INTEGER);

  return (collateralValue * 10_000n) / requiredValue;
}

// ── Surplus harvest ─────────────────────────────────────────────────────────
async function checkAndHarvestSurplus(
  connection: Connection,
  program: Program<any>,
  keypair: Keypair,
  pythReceiver: PythSolanaReceiver,
  pythClient: PythClient,
  positionPda: PublicKey,
  position: Position,
  collateralMint: PublicKey,
  currentPrice: PythPrice,
  targetFeedId: string
): Promise<void> {
  const targetDecimals    = 9;  // extend lookup in production
  const targetAmt         = BigInt(position.targetTokenAmount.toString());
  const borrow            = BigInt(position.borrowAmount.toString());
  const threshBps         = BigInt(position.surplusThresholdBps);
  const bufBps            = BigInt(position.safetyBufferBps);

  // Off-chain pre-check — same math as math.rs
  const priceScaled  = BigInt(Math.floor(PythClient.toUsdPrice(currentPrice) * 1e6));
  const colValue     = (targetAmt * priceScaled) / BigInt(10 ** targetDecimals);
  if (colValue <= borrow) return;

  const surplus  = colValue - borrow;
  const trigger  = (borrow * threshBps) / 10_000n;
  if (surplus <= trigger) return;

  const reserve  = (borrow * bufBps) / 10_000n;
  if (surplus <= reserve) return;

  const extractable = surplus - reserve;
  const usdcDisplay = Number(extractable) / 1e6;

  console.log(
    `  💰 Harvest: ${positionPda.toString()} extractable≈$${usdcDisplay.toFixed(2)} USDC`
  );

  try {
    const { usdcHarvested } = await buildHarvestSurplusTx({
      program,
      connection,
      pythReceiver,
      pythClient,
      caller:      { publicKey: keypair.publicKey },
      position,
      positionPda,
      targetMint:  position.targetMint,
      targetFeedId,
      targetDecimals,
      slippageBps: 50,
      jupiterApiKey: JUPITER_API_KEY,
      priorityFeeMicroLamports: PRIORITY_FEE,
    });
    console.log(`  ✅ Harvested ${Number(usdcHarvested) / 1e6} USDC → owner wallet`);
  } catch (err: any) {
    const msg = err?.message ?? String(err);
    // These are expected non-errors — log quietly
    if (msg.includes("SurplusBelowThreshold") || msg.includes("below threshold") ||
        msg.includes("rounds to zero") || msg.includes("safety reserve")) {
      return;
    }
    console.error(`  Harvest failed for ${positionPda}: ${msg}`);
  }
}

// ── Liquidation ─────────────────────────────────────────────────────────────
async function executeLiquidation(
  connection: Connection,
  program: Program<any>,
  keypair: Keypair,
  pythReceiver: PythSolanaReceiver,
  pythClient: PythClient,
  candidate: LiquidationCandidate,
  collateralMint: PublicKey,
  liquidationThresholdBps: number
): Promise<void> {
  const { positionPda, position, currentPrice } = candidate;
  const liquidator = keypair.publicKey;
  const targetMint = position.targetMint;
  const owner      = position.owner;

  console.log(`\n🔴 Liquidating position ${positionPda.toString()}`);
  console.log(`   Owner:  ${owner.toString()}`);
  console.log(`   Health: ${candidate.healthFactor}`);
  console.log(`   Borrow: ${position.borrowAmount.toString()}`);

  const [protocolConfig] = findProtocolConfigPda(PROGRAM_ID);
  const [poolState]      = findPoolStatePda(collateralMint, PROGRAM_ID);
  const [liquidityPool]  = findLiquidityPoolPda(collateralMint, PROGRAM_ID);
  const [vaultAuthority] = findVaultAuthorityPda(PROGRAM_ID);
  const [, ]             = findPositionPda(owner, targetMint, PROGRAM_ID);
  const [positionVault]  = findPositionVaultPda(owner, targetMint, PROGRAM_ID);

  const liquidatorCollateral = getAssociatedTokenAddressSync(collateralMint, liquidator);
  const ownerCollateral      = getAssociatedTokenAddressSync(collateralMint, owner);

  // Determine target feed ID based on target mint
  // In production: maintain a mint → feedId map
  const targetFeedId  = FEED_IDS.SOL_USD; // extend this lookup in production
  const targetDecimals = 9;               // extend this lookup in production

  // ── 1. Jupiter quote: target → collateral ─────────────────────────────
  const targetAmount = BigInt(position.targetTokenAmount.toString());
  let quote;
  try {
    quote = await fetchJupiterQuote(
      targetMint,
      collateralMint,
      targetAmount,
      SLIPPAGE_BPS,
      JUPITER_API_KEY,
      64
    );
  } catch (err) {
    console.error("  Failed to get Jupiter quote:", err);
    return;
  }

  const minimumCollateralOut = quote.otherAmountThreshold;

  let swapIxs;
  try {
    swapIxs = await fetchJupiterSwapInstructions(
      quote,
      liquidator,
      liquidityPool,
      JUPITER_API_KEY
    );
  } catch (err) {
    console.error("  Failed to get swap instructions:", err);
    return;
  }

  const jupiterSwapIx = deserializeInstruction(swapIxs.swapInstruction);
  const setupIxs      = swapIxs.setupInstructions.map(deserializeInstruction);
  const cleanupIx     = swapIxs.cleanupInstruction
    ? deserializeInstruction(swapIxs.cleanupInstruction)
    : null;
  const altAccounts   = await loadAddressLookupTables(connection, swapIxs.addressLookupTableAddresses);

  // ── 2. Pyth price for target token ────────────────────────────────────
  let pythBinaryData: string[];
  try {
    const updates = await pythClient.getLatestPriceUpdates([targetFeedId]);
    pythBinaryData = updates.binaryData;
  } catch (err) {
    console.error("  Failed to fetch Pyth price:", err);
    return;
  }

  // ── 3. liquidate_position instruction ─────────────────────────────────
  const liquidateIx: TransactionInstruction = await program.methods
    .liquidatePosition({
      minimumCollateralOut: new BN(minimumCollateralOut),
      targetFeedId:         targetFeedId.replace("0x", ""),
      targetDecimals,
    })
    .accountsStrict({
      protocolConfig,
      poolState,
      position:                    positionPda,
      positionVault,
      liquidityPool,
      liquidatorCollateralAccount: liquidatorCollateral,
      ownerCollateralAccount:      ownerCollateral,
      vaultAuthority,
      collateralMint,
      targetMint,
      priceUpdate:                 PublicKey.default, // filled by Pyth builder
      liquidator,
      tokenProgram:                TOKEN_PROGRAM_ID,
    })
    .instruction();

  // ── 4. Compose with Pyth builder ──────────────────────────────────────
  const txBuilder = pythReceiver.newTransactionBuilder({ closeUpdateAccounts: true });
  await txBuilder.addPostPriceUpdates(pythBinaryData);

  await txBuilder.addPriceConsumerInstructions(async (getPriceUpdateAccount) => {
    const priceUpdatePda = getPriceUpdateAccount(targetFeedId.replace("0x", ""));
    const patchedLiqIx   = patchDefaultPubkey(liquidateIx, priceUpdatePda);

    return [
      ...setupIxs.map((ix) => ({ instruction: ix, signers: [] })),
      { instruction: jupiterSwapIx, signers: [] },
      ...(cleanupIx ? [{ instruction: cleanupIx, signers: [] }] : []),
      { instruction: patchedLiqIx, signers: [] },
    ];
  });

  try {
    const versionedTxs = await txBuilder.buildVersionedTransactions({
      computeUnitPriceMicroLamports: PRIORITY_FEE,
      computeUnitLimitMultiple:      1.3,
      addressLookupTableAccounts:    altAccounts,
    });

    for (const { tx } of versionedTxs) {
      const sig = await connection.sendTransaction(tx, {
        skipPreflight: false,
        maxRetries:    3,
      });
      await connection.confirmTransaction(sig, "confirmed");
      console.log(`  ✅ Liquidation confirmed: ${sig}`);
    }
  } catch (err: any) {
    // Parse Anchor error codes for better debugging
    const logs: string[] = err?.logs ?? [];
    const anchorErr = logs.find((l) => l.includes("Error Code:"));
    if (anchorErr) {
      console.error(`  Anchor error: ${anchorErr}`);
    } else {
      console.error("  Liquidation tx failed:", err?.message ?? err);
    }
  }
}

// ── Main loop ────────────────────────────────────────────────────────────────
async function main() {
  console.log("🤖 Keeper bot starting...");
  console.log(`   Program:    ${PROGRAM_ID.toString()}`);
  console.log(`   RPC:        ${RPC_URL}`);
  console.log(`   Poll every: ${POLL_INTERVAL_MS}ms`);

  const connection   = new Connection(RPC_URL, { commitment: "confirmed" });
  const keypair      = loadWallet();
  const program      = await loadProgram(connection, keypair);
  const pythClient   = new PythClient(HERMES_URL);
  const pythReceiver = new PythSolanaReceiver({
    connection,
    wallet: new Wallet(keypair),
  });

  // Load protocol config to get liquidation threshold
  const [protocolConfigPda] = findProtocolConfigPda(PROGRAM_ID);
  const protocolConfig = await (program.account as any).protocolConfig.fetch(
    protocolConfigPda
  );
  const liquidationThresholdBps = protocolConfig.liquidationThresholdBps as number;

  console.log(`   Liquidation threshold: ${liquidationThresholdBps} bps`);
  console.log("   Watching for unhealthy positions...\n");

  // Price cache — updated by SSE stream
  const priceCache = new Map<string, PythPrice>();

  // Start streaming all prices we need
  const stopStreaming = await pythClient.streamPriceUpdates(
    Object.values(FEED_IDS),
    async (prices) => {
      prices.forEach((price, feedId) => priceCache.set(feedId, price));
    },
    (err) => console.error("Price stream error:", err)
  );

  // Position check loop
  const checkPositions = async () => {
    try {
      // Fetch all Position accounts
      const allPositions = await (program.account as any).position.all();

      if (allPositions.length === 0) {
        console.log(`[${new Date().toISOString()}] No open positions`);
        return;
      }

      console.log(
        `[${new Date().toISOString()}] Checking ${allPositions.length} positions...`
      );

      const liquidationCandidates: LiquidationCandidate[] = [];

      for (const { publicKey: positionPda, account: position } of allPositions) {
        if (!position.swapRecorded) continue;

        const targetFeedId = FEED_IDS.SOL_USD; // extend lookup in production
        const currentPrice = priceCache.get(targetFeedId);
        if (!currentPrice) continue;

        if (!PythClient.validateAge(currentPrice, 30)) {
          console.warn(`Stale price for ${targetFeedId} — skipping`);
          continue;
        }
        if (!PythClient.validateConfidence(currentPrice, 100)) {
          console.warn(`Wide confidence for ${targetFeedId} — skipping`);
          continue;
        }

        const healthFactor = calculateHealthFactor(
          position,
          currentPrice,
          liquidationThresholdBps,
          9
        );

        // ── Liquidation check ─────────────────────────────────────────────
        if (healthFactor < 10_000n) {
          liquidationCandidates.push({ positionPda, position, healthFactor, currentPrice });
          console.log(`  ⚠️  Unhealthy: ${positionPda.toString()} health=${healthFactor}`);
          continue; // skip harvest — this position is being liquidated
        }

        // ── Surplus harvest check ──────────────────────────────────────────
        if (
          position.surplusThresholdBps > 0 &&
          position.harvestWallet &&
          !position.harvestWallet.equals(PublicKey.default)
        ) {
          try {
            await checkAndHarvestSurplus(
              connection,
              program,
              keypair,
              pythReceiver,
              pythClient,
              positionPda,
              position,
              COLLATERAL_MINT,
              currentPrice,
              targetFeedId
            );
          } catch (err: any) {
            // Non-fatal — log and continue to next position
            const msg = err?.message ?? String(err);
            if (
              !msg.includes("SurplusBelowThreshold") &&
              !msg.includes("below trigger threshold") &&
              !msg.includes("rounds to zero")
            ) {
              console.error(`  Harvest check error for ${positionPda}: ${msg}`);
            }
          }
        }
      }

      // Process liquidation candidates sorted by worst health first
      liquidationCandidates.sort((a, b) => Number(a.healthFactor - b.healthFactor));
      for (const candidate of liquidationCandidates) {
        await executeLiquidation(
          connection,
          program,
          keypair,
          pythReceiver,
          pythClient,
          candidate,
          COLLATERAL_MINT,
          liquidationThresholdBps
        );
      }
    } catch (err) {
      console.error("Error in position check loop:", err);
    }
  };

  // Run immediately then on interval
  await checkPositions();
  const interval = setInterval(checkPositions, POLL_INTERVAL_MS);

  // Graceful shutdown
  process.on("SIGINT", () => {
    console.log("\nShutting down keeper bot...");
    stopStreaming();
    clearInterval(interval);
    process.exit(0);
  });
}

function patchDefaultPubkey(
  ix: TransactionInstruction,
  newKey: PublicKey
): TransactionInstruction {
  return new TransactionInstruction({
    programId: ix.programId,
    keys: ix.keys.map((k) =>
      k.pubkey.equals(PublicKey.default) ? { ...k, pubkey: newKey } : k
    ),
    data: ix.data,
  });
}

main().catch((err) => {
  console.error("Fatal keeper error:", err);
  process.exit(1);
});
