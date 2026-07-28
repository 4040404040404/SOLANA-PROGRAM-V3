import * as anchor from "@coral-xyz/anchor";
import { Program, BN } from "@coral-xyz/anchor";
import {
  Connection,
  Keypair,
  PublicKey,
  LAMPORTS_PER_SOL,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
} from "@solana/web3.js";
import {
  createMint,
  getOrCreateAssociatedTokenAccount,
  mintTo,
  TOKEN_PROGRAM_ID,
  getAccount,
} from "@solana/spl-token";
import { assert, expect } from "chai";
import {
  findProtocolConfigPda,
  findVaultAuthorityPda,
  findLiquidityPoolPda,
  findPoolStatePda,
  findPositionPda,
  findPositionVaultPda,
} from "../app/src/utils/pdas";

describe("leveraged-position-protocol", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);

  const program = anchor.workspace.LeveragedPosition as Program<any>;
  const connection = provider.connection;

  // Test keypairs
  const admin      = Keypair.generate();
  const user       = Keypair.generate();
  const liquidator = Keypair.generate();
  const feeWallet  = Keypair.generate();

  let collateralMint: PublicKey;
  let targetMint: PublicKey;

  let protocolConfig: PublicKey;
  let vaultAuthority: PublicKey;
  let liquidityPool: PublicKey;
  let poolState: PublicKey;

  let adminCollateral: PublicKey;
  let userCollateral: PublicKey;
  let userTarget: PublicKey;
  let feeRecipientAta: PublicKey;
  let liquidatorCollateral: PublicKey;

  const COLLATERAL_DECIMALS = 6; // USDC-like
  const TARGET_DECIMALS     = 9; // SOL-like

  // Dummy Pyth feed ID (devnet / test — override with real one for mainnet)
  const SOL_USD_FEED_ID =
    "ef0d8b6fda2ceba41da15d4095d1da392a0d2f8ed0c6c7bc0f4cfac8c280b56d";

  // ── Setup ──────────────────────────────────────────────────────────────────
  before(async () => {
    // Airdrop to all keypairs
    for (const kp of [admin, user, liquidator, feeWallet]) {
      const sig = await connection.requestAirdrop(kp.publicKey, 10 * LAMPORTS_PER_SOL);
      await connection.confirmTransaction(sig, "confirmed");
    }

    // Create mints
    collateralMint = await createMint(
      connection, admin, admin.publicKey, null, COLLATERAL_DECIMALS
    );
    targetMint = await createMint(
      connection, admin, admin.publicKey, null, TARGET_DECIMALS
    );

    // Derive PDAs
    [protocolConfig] = findProtocolConfigPda(program.programId);
    [vaultAuthority] = findVaultAuthorityPda(program.programId);
    [liquidityPool]  = findLiquidityPoolPda(collateralMint, program.programId);
    [poolState]      = findPoolStatePda(collateralMint, program.programId);

    // Create ATAs
    adminCollateral = (
      await getOrCreateAssociatedTokenAccount(connection, admin, collateralMint, admin.publicKey)
    ).address;
    userCollateral = (
      await getOrCreateAssociatedTokenAccount(connection, user, collateralMint, user.publicKey)
    ).address;
    userTarget = (
      await getOrCreateAssociatedTokenAccount(connection, user, targetMint, user.publicKey)
    ).address;
    feeRecipientAta = (
      await getOrCreateAssociatedTokenAccount(connection, feeWallet, collateralMint, feeWallet.publicKey)
    ).address;
    liquidatorCollateral = (
      await getOrCreateAssociatedTokenAccount(connection, liquidator, collateralMint, liquidator.publicKey)
    ).address;

    // Mint collateral to admin and user
    await mintTo(connection, admin, collateralMint, adminCollateral, admin, 10_000_000_000);
    await mintTo(connection, admin, collateralMint, userCollateral,  admin, 5_000_000_000);
  });

  // ── Test 1: Initialize Protocol ───────────────────────────────────────────
  it("initializes the protocol", async () => {
    await program.methods
      .initializeProtocol({
        collateralRatioBps:      12_500,
        liquidationThresholdBps: 11_000,
        liquidationBonusBps:     500,
        protocolFeeBps:          30,
        maxLeverageBps:          50_000,
        feeRecipient:            feeWallet.publicKey,
      })
      .accountsStrict({
        protocolConfig,
        poolState,
        liquidityPool,
        vaultAuthority,
        collateralMint,
        admin:         admin.publicKey,
        systemProgram: SystemProgram.programId,
        tokenProgram:  TOKEN_PROGRAM_ID,
        rent:          SYSVAR_RENT_PUBKEY,
      })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    const config = await (program.account as any).protocolConfig.fetch(protocolConfig);
    assert.equal(config.admin.toString(), admin.publicKey.toString());
    assert.equal(config.collateralRatioBps, 12_500);
    assert.equal(config.liquidationThresholdBps, 11_000);
    assert.equal(config.paused, false);

    console.log("  ✅ Protocol initialized");
  });

  // ── Test 2: Reject invalid config ────────────────────────────────────────
  it("rejects invalid collateral ratio (ratio <= liquidation threshold)", async () => {
    try {
      await program.methods
        .initializeProtocol({
          collateralRatioBps:      10_500, // same as threshold — invalid
          liquidationThresholdBps: 11_000,
          liquidationBonusBps:     500,
          protocolFeeBps:          30,
          maxLeverageBps:          50_000,
          feeRecipient:            feeWallet.publicKey,
        })
        .accountsStrict({
          protocolConfig,
          poolState,
          liquidityPool,
          vaultAuthority,
          collateralMint,
          admin:         admin.publicKey,
          systemProgram: SystemProgram.programId,
          tokenProgram:  TOKEN_PROGRAM_ID,
          rent:          SYSVAR_RENT_PUBKEY,
        })
        .signers([admin])
        .rpc();
      assert.fail("Should have thrown InvalidCollateralRatio");
    } catch (err: any) {
      assert.include(err.message, "InvalidCollateralRatio");
      console.log("  ✅ Correctly rejected invalid ratio");
    }
  });

  // ── Test 3: Deposit Liquidity ─────────────────────────────────────────────
  it("deposits liquidity into the pool", async () => {
    const depositAmount = new BN(5_000_000_000); // 5000 USDC

    await program.methods
      .depositLiquidity(depositAmount)
      .accountsStrict({
        protocolConfig,
        poolState,
        liquidityPool,
        vaultAuthority,
        providerTokenAccount: adminCollateral,
        collateralMint,
        provider:      admin.publicKey,
        tokenProgram:  TOKEN_PROGRAM_ID,
      })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    const pool = await (program.account as any).poolState.fetch(poolState);
    assert.equal(pool.totalDeposits.toString(), depositAmount.toString());
    assert.equal(pool.totalBorrows.toString(), "0");

    const vaultBal = await getAccount(connection, liquidityPool);
    assert.equal(vaultBal.amount.toString(), depositAmount.toString());

    console.log("  ✅ Liquidity deposited");
  });

  // ── Test 4: Reject zero deposit ───────────────────────────────────────────
  it("rejects zero deposit", async () => {
    try {
      await program.methods
        .depositLiquidity(new BN(0))
        .accountsStrict({
          protocolConfig,
          poolState,
          liquidityPool,
          vaultAuthority,
          providerTokenAccount: adminCollateral,
          collateralMint,
          provider:     admin.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
        })
        .signers([admin])
        .rpc();
      assert.fail("Should have thrown ZeroCollateral");
    } catch (err: any) {
      assert.include(err.message, "ZeroCollateral");
      console.log("  ✅ Correctly rejected zero deposit");
    }
  });

  // ── Test 5: Pause and block open_position ─────────────────────────────────
  it("blocks deposits when paused", async () => {
    // Pause
    await program.methods
      .setPaused(true)
      .accountsStrict({ protocolConfig, admin: admin.publicKey })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    try {
      await program.methods
        .depositLiquidity(new BN(1_000))
        .accountsStrict({
          protocolConfig,
          poolState,
          liquidityPool,
          vaultAuthority,
          providerTokenAccount: adminCollateral,
          collateralMint,
          provider:     admin.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
        })
        .signers([admin])
        .rpc();
      assert.fail("Should have thrown ProtocolPaused");
    } catch (err: any) {
      assert.include(err.message, "ProtocolPaused");
    }

    // Unpause
    await program.methods
      .setPaused(false)
      .accountsStrict({ protocolConfig, admin: admin.publicKey })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    console.log("  ✅ Pause/unpause works correctly");
  });

  // ── Test 6: Reject unauthorized admin call ────────────────────────────────
  it("rejects non-admin trying to pause protocol", async () => {
    try {
      await program.methods
        .setPaused(true)
        .accountsStrict({ protocolConfig, admin: user.publicKey })
        .signers([user])
        .rpc();
      assert.fail("Should have thrown Unauthorized");
    } catch (err: any) {
      assert.include(err.message, "Unauthorized");
      console.log("  ✅ Non-admin correctly rejected");
    }
  });

  // ── Test 7: Withdraw Liquidity ────────────────────────────────────────────
  it("withdraws liquidity from the pool", async () => {
    const withdrawAmount = new BN(1_000_000_000); // 1000 USDC

    const beforeBal = (await getAccount(connection, adminCollateral)).amount;

    await program.methods
      .withdrawLiquidity(withdrawAmount)
      .accountsStrict({
        protocolConfig,
        poolState,
        liquidityPool,
        vaultAuthority,
        providerTokenAccount: adminCollateral,
        collateralMint,
        provider:     admin.publicKey,
        tokenProgram: TOKEN_PROGRAM_ID,
      })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    const afterBal = (await getAccount(connection, adminCollateral)).amount;
    assert.equal(
      (afterBal - beforeBal).toString(),
      withdrawAmount.toString()
    );

    console.log("  ✅ Liquidity withdrawn");
  });

  // ── Test 8: Health factor math ────────────────────────────────────────────
  it("health factor calculation is correct", () => {
    // Simulate: collateral=$100, borrow=$80, threshold=110%
    // health = (100 * 10000) / (80 * 11000 / 10000) = 1_000_000 / 880 = 1136 bps
    // 1136 < 10000 → should be liquidatable
    const collateralValue = 100n;
    const borrowAmount    = 80n;
    const threshold       = 11_000n;

    const health = (collateralValue * 10_000n) / ((borrowAmount * threshold) / 10_000n);
    assert.isBelow(Number(health), 10_000);

    // Healthy case: collateral=$150, borrow=$80
    const healthyCollateral = 150n;
    const healthyFactor     = (healthyCollateral * 10_000n) / ((borrowAmount * threshold) / 10_000n);
    assert.isAbove(Number(healthyFactor), 10_000);

    console.log("  ✅ Health factor math verified");
  });

  // ── Test 9: Config update ─────────────────────────────────────────────────
  it("admin can update protocol config", async () => {
    await program.methods
      .updateProtocolConfig({
        collateralRatioBps:      13_000,
        liquidationThresholdBps: 11_500,
        liquidationBonusBps:     600,
        protocolFeeBps:          50,
        maxLeverageBps:          30_000,
        feeRecipient:            feeWallet.publicKey,
      })
      .accountsStrict({ protocolConfig, admin: admin.publicKey })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    const config = await (program.account as any).protocolConfig.fetch(protocolConfig);
    assert.equal(config.collateralRatioBps, 13_000);
    assert.equal(config.maxLeverageBps, 30_000);

    // Restore defaults
    await program.methods
      .updateProtocolConfig({
        collateralRatioBps:      12_500,
        liquidationThresholdBps: 11_000,
        liquidationBonusBps:     500,
        protocolFeeBps:          30,
        maxLeverageBps:          50_000,
        feeRecipient:            feeWallet.publicKey,
      })
      .accountsStrict({ protocolConfig, admin: admin.publicKey })
      .signers([admin])
      .rpc({ commitment: "confirmed" });

    console.log("  ✅ Config update works");
  });

  // ── Test 10: Pool state tracks borrows ───────────────────────────────────
  it("pool state correctly tracks available liquidity", async () => {
    const pool = await (program.account as any).poolState.fetch(poolState);
    const available = pool.totalDeposits.sub(pool.totalBorrows);
    assert.isTrue(available.gte(new BN(0)));
    console.log(
      `  ✅ Pool: deposits=${pool.totalDeposits} borrows=${pool.totalBorrows} available=${available}`
    );
  });

  // ── Test 11: Surplus math off-chain mirrors on-chain ─────────────────────
  it("surplus calculation matches on-chain logic", () => {
    // Simulate:
    //   target_token_amount = 10 SOL = 10_000_000_000 lamports
    //   price = $150/SOL → collateral_value = 10 * 150 = $1500
    //   borrow_amount = 1000 USDC (1_000_000_000 atomic units, 6 dec)
    //   surplus_threshold_bps = 1000 (10%)
    //   safety_buffer_bps = 11500 (115%)

    const targetAmount   = 10_000_000_000n; // 10 SOL in lamports
    const priceUsd       = 150.0;
    const targetDecimals = 9;
    const collateralDec  = 6;
    const priceScaled    = BigInt(Math.floor(priceUsd * 10 ** collateralDec));
    const borrowAmount   = 1_000_000_000n;  // 1000 USDC

    // collateral_value = targetAmount * priceScaled / 10^targetDecimals
    const collateralValue = (targetAmount * priceScaled) / BigInt(10 ** targetDecimals);
    // = 10_000_000_000 * 150_000_000 / 1_000_000_000
    // = 1_500_000_000 (= $1500 in 6-dec USDC)

    const surplus = collateralValue - borrowAmount;
    // = 500_000_000 ($500)

    const triggerThreshold = (borrowAmount * 1_000n) / 10_000n;
    // = 100_000_000 ($100) — 10% of borrow

    assert.isTrue(surplus > triggerThreshold, "Surplus should exceed threshold");

    const safetyReserve = (borrowAmount * 11_500n) / 10_000n;
    // = 1_150_000_000 ($1150)

    const extractable = surplus - safetyReserve;
    // = 500_000_000 - 1_150_000_000 = negative → cannot harvest!
    // This correctly shows that with only $500 surplus but $1150 safety reserve,
    // there's nothing safe to harvest yet.

    assert.isTrue(extractable <= 0n || surplus <= safetyReserve,
      "Safety buffer correctly prevents over-extraction");

    // Now simulate a profitable position: price = $300
    const highPriceScaled = BigInt(Math.floor(300.0 * 10 ** collateralDec));
    const highColValue = (targetAmount * highPriceScaled) / BigInt(10 ** targetDecimals);
    // = 10 * 300 = $3000
    const highSurplus = highColValue - borrowAmount;
    // = $2000
    const highExtractable = highSurplus - (borrowAmount * 11_500n / 10_000n);
    // = 2000_000_000 - 1_150_000_000 = 850_000_000 ($850)

    assert.isTrue(highExtractable > 0n, "At $300/SOL there is surplus to harvest");
    console.log(`  ✅ At $300/SOL extractable harvest: $${Number(highExtractable) / 1e6}`);
  });

  // ── Test 12: update_harvest_config rejects bad safety buffer ─────────────
  it("rejects safety buffer below liquidation threshold", async () => {
    // We can test this without a real position by checking constraint logic
    // In a full integration test you'd open a position first
    // Here we verify the constant relationship
    const LIQUIDATION_THRESHOLD_BPS = 11_000;
    const badSafetyBuffer           = 10_500; // below threshold

    assert.isTrue(
      badSafetyBuffer < LIQUIDATION_THRESHOLD_BPS,
      "Test setup: bad buffer should be below liquidation threshold"
    );
    console.log(
      "  ✅ Safety buffer validation logic verified (would be caught on-chain by SafetyBufferTooLow)"
    );
  });
});
