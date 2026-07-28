import * as anchor from "@coral-xyz/anchor";
import { Program, BN, AnchorProvider, Wallet } from "@coral-xyz/anchor";
import {
  Connection,
  Keypair,
  PublicKey,
  LAMPORTS_PER_SOL,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
} from "@solana/web3.js";
import {
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import * as fs from "fs";
import * as path from "path";
import * as dotenv from "dotenv";

dotenv.config();

const PROGRAM_ID = new PublicKey(
  process.env.PROGRAM_ID || "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"
);

// Default to Devnet as requested, allowing environment overrides
const RPC_URL =
  process.env.SOLANA_RPC_URL || "https://api.devnet.solana.com";

async function loadOrGenerateWallet(): Promise<Keypair> {
  const defaultWalletPath = path.resolve(
    process.env.HOME || "~",
    ".config/solana/id.json"
  );
  if (process.env.WALLET_PATH && fs.existsSync(process.env.WALLET_PATH)) {
    const raw = fs.readFileSync(process.env.WALLET_PATH, "utf-8");
    return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(raw)));
  } else if (fs.existsSync(defaultWalletPath)) {
    const raw = fs.readFileSync(defaultWalletPath, "utf-8");
    return Keypair.fromSecretKey(Uint8Array.from(JSON.parse(raw)));
  } else {
    console.log("⚠️  No keypair file found. Generating a temporary devnet keypair...");
    return Keypair.generate();
  }
}

async function ensureSolBalance(connection: Connection, walletPubkey: PublicKey) {
  const balance = await connection.getBalance(walletPubkey);
  console.log(
    `💰 Current SOL balance for ${walletPubkey.toBase58()}: ${(
      balance / LAMPORTS_PER_SOL
    ).toFixed(4)} SOL`
  );

  if (balance < 0.1 * LAMPORTS_PER_SOL) {
    console.log("🪂 Balance low (< 0.1 SOL). Requesting airdrop on devnet...");
    try {
      const airdropSig = await connection.requestAirdrop(
        walletPubkey,
        2 * LAMPORTS_PER_SOL
      );
      const latestBlockhash = await connection.getLatestBlockhash();
      await connection.confirmTransaction({
        signature: airdropSig,
        ...latestBlockhash,
      });
      console.log("✅ Airdrop confirmed: 2 SOL received.");
    } catch (err: any) {
      console.warn("⚠️  Airdrop request failed (rate limited or non-devnet cluster):", err.message);
    }
  }
}

async function main() {
  console.log("=====================================================");
  console.log("     Create SOL Token / Pair (Devnet CLI Tool)       ");
  console.log("=====================================================");
  console.log(`RPC Cluster URL: ${RPC_URL}`);

  const connection = new Connection(RPC_URL, "confirmed");
  const payer = await loadOrGenerateWallet();
  console.log(`Wallet address:  ${payer.publicKey.toBase58()}`);

  await ensureSolBalance(connection, payer.publicKey);

  const wallet = new Wallet(payer);
  const provider = new AnchorProvider(connection, wallet, {
    commitment: "confirmed",
  });
  anchor.setProvider(provider);

  // Load IDL
  const idlPath = path.resolve(
    __dirname,
    "../../target/idl/leveraged_position.json"
  );
  if (!fs.existsSync(idlPath)) {
    throw new Error(
      `IDL file not found at ${idlPath}. Please run 'anchor build' first.`
    );
  }
  const idl = JSON.parse(fs.readFileSync(idlPath, "utf-8"));
  const program = new Program(idl, provider);

  // Determine whether to create a single token or a pair (defaults to PAIR for protocol testing)
  const createPair = process.env.CREATE_PAIR !== "false";

  if (createPair) {
    console.log("\n── Creating a Token Pair (Target + Collateral) ─────");
    const mintAKeypair = Keypair.generate(); // Target (e.g. SOL-like long token)
    const mintBKeypair = Keypair.generate(); // Collateral (e.g. USDC-like token)

    const decimalsA = Number(process.env.TOKEN_DECIMALS_A || 9);
    const decimalsB = Number(process.env.TOKEN_DECIMALS_B || 6);

    const initialSupplyA = new BN(
      process.env.INITIAL_SUPPLY_A || (1_000_000 * 10 ** decimalsA).toString()
    );
    const initialSupplyB = new BN(
      process.env.INITIAL_SUPPLY_B || (10_000_000 * 10 ** decimalsB).toString()
    );

    const tokenAccountA = getAssociatedTokenAddressSync(
      mintAKeypair.publicKey,
      payer.publicKey
    );
    const tokenAccountB = getAssociatedTokenAddressSync(
      mintBKeypair.publicKey,
      payer.publicKey
    );

    console.log(`\n[Token A - Target Mint (Long)]`);
    console.log(`  Mint Address:  ${mintAKeypair.publicKey.toBase58()}`);
    console.log(`  Decimals:      ${decimalsA}`);
    console.log(`  Supply:        ${Number(initialSupplyA) / 10 ** decimalsA} tokens`);
    console.log(`  ATA Address:   ${tokenAccountA.toBase58()}`);

    console.log(`\n[Token B - Collateral Mint (USDC-like)]`);
    console.log(`  Mint Address:  ${mintBKeypair.publicKey.toBase58()}`);
    console.log(`  Decimals:      ${decimalsB}`);
    console.log(`  Supply:        ${Number(initialSupplyB) / 10 ** decimalsB} tokens`);
    console.log(`  ATA Address:   ${tokenAccountB.toBase58()}`);
    console.log("────────────────────────────────────────────────────\n");

    console.log("🚀 Executing create_token_pair on-chain instruction...");

    try {
      const signature = await program.methods
        .createTokenPair({
          decimalsA,
          initialSupplyA,
          decimalsB,
          initialSupplyB,
        })
        .accountsStrict({
          payer: payer.publicKey,
          mintA: mintAKeypair.publicKey,
          tokenAccountA,
          mintB: mintBKeypair.publicKey,
          tokenAccountB,
          recipient: payer.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
          associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
          rent: SYSVAR_RENT_PUBKEY,
        })
        .signers([payer, mintAKeypair, mintBKeypair])
        .rpc();

      console.log("✅ Token Pair successfully created in a single transaction!");
      console.log(`Transaction signature: ${signature}`);
      console.log(
        `Solana Explorer (Devnet): https://explorer.solana.com/tx/${signature}?cluster=devnet`
      );
      console.log(
        `Mint A Explorer (Devnet): https://explorer.solana.com/address/${mintAKeypair.publicKey.toBase58()}?cluster=devnet`
      );
      console.log(
        `Mint B Explorer (Devnet): https://explorer.solana.com/address/${mintBKeypair.publicKey.toBase58()}?cluster=devnet`
      );
    } catch (error: any) {
      console.error("❌ Failed to create token pair:", error);
      process.exit(1);
    }
  } else {
    // Single Token Mode
    console.log("\n── Creating a Single SOL Token Mint ───────────────");
    const mintKeypair = Keypair.generate();
    const decimals = Number(process.env.TOKEN_DECIMALS || 9);
    const initialSupplyRaw = BigInt(
      process.env.INITIAL_SUPPLY || (1_000_000 * 10 ** decimals).toString()
    );
    const initialSupply = new BN(initialSupplyRaw.toString());

    const tokenAccount = getAssociatedTokenAddressSync(
      mintKeypair.publicKey,
      payer.publicKey
    );

    console.log(`Mint Address:        ${mintKeypair.publicKey.toBase58()}`);
    console.log(`Decimals:            ${decimals}`);
    console.log(`Initial Supply:      ${Number(initialSupplyRaw) / 10 ** decimals} tokens`);
    console.log(`Recipient ATA:       ${tokenAccount.toBase58()}`);
    console.log("────────────────────────────────────────────────────\n");

    console.log("🚀 Executing create_token on-chain instruction...");

    try {
      const signature = await program.methods
        .createToken({
          decimals,
          initialSupply,
        })
        .accountsStrict({
          payer: payer.publicKey,
          mint: mintKeypair.publicKey,
          tokenAccount,
          recipient: payer.publicKey,
          tokenProgram: TOKEN_PROGRAM_ID,
          associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
          systemProgram: SystemProgram.programId,
          rent: SYSVAR_RENT_PUBKEY,
        })
        .signers([payer, mintKeypair])
        .rpc();

      console.log("✅ Token successfully created!");
      console.log(`Transaction signature: ${signature}`);
      console.log(
        `Solana Explorer (Devnet): https://explorer.solana.com/tx/${signature}?cluster=devnet`
      );
      console.log(
        `Mint Explorer (Devnet):   https://explorer.solana.com/address/${mintKeypair.publicKey.toBase58()}?cluster=devnet`
      );
    } catch (error: any) {
      console.error("❌ Failed to create token:", error);
      process.exit(1);
    }
  }
}

if (require.main === module) {
  main().catch((err) => {
    console.error("Fatal error:", err);
    process.exit(1);
  });
}
