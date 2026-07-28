import {
  Keypair,
  PublicKey,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
} from "@solana/web3.js";
import {
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
  getAssociatedTokenAddressSync,
} from "@solana/spl-token";
import { Program, BN } from "@coral-xyz/anchor";
import {
  CreateTokenParams,
  CreateTokenPairParams,
  MintTokenParams,
} from "../types";

/**
 * Builds and executes an on-chain transaction to create an SPL Token Mint and
 * Associated Token Account using the LeveragedPosition Anchor program's `createToken` instruction.
 */
export async function createSolToken(
  program: Program<any>,
  payer: Keypair,
  mintKeypair: Keypair,
  decimals: number,
  initialSupply: BN,
  recipient?: PublicKey
): Promise<{
  mint: PublicKey;
  tokenAccount: PublicKey;
  signature: string;
}> {
  const recipientPubkey = recipient || payer.publicKey;
  const tokenAccount = getAssociatedTokenAddressSync(
    mintKeypair.publicKey,
    recipientPubkey
  );

  const params: CreateTokenParams = {
    decimals,
    initialSupply,
  };

  const signature = await program.methods
    .createToken(params)
    .accountsStrict({
      payer: payer.publicKey,
      mint: mintKeypair.publicKey,
      tokenAccount,
      recipient: recipientPubkey,
      tokenProgram: TOKEN_PROGRAM_ID,
      associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
      rent: SYSVAR_RENT_PUBKEY,
    })
    .signers([payer, mintKeypair])
    .rpc();

  return {
    mint: mintKeypair.publicKey,
    tokenAccount,
    signature,
  };
}

/**
 * Builds and executes an on-chain transaction to create a PAIR of SPL Token Mints
 * (e.g. Target token + Collateral token) and their Associated Token Accounts in a single
 * atomic transaction using the `createTokenPair` instruction.
 */
export async function createSolTokenPair(
  program: Program<any>,
  payer: Keypair,
  mintAKeypair: Keypair,
  mintBKeypair: Keypair,
  decimalsA: number,
  initialSupplyA: BN,
  decimalsB: number,
  initialSupplyB: BN,
  recipient?: PublicKey
): Promise<{
  mintA: PublicKey;
  tokenAccountA: PublicKey;
  mintB: PublicKey;
  tokenAccountB: PublicKey;
  signature: string;
}> {
  const recipientPubkey = recipient || payer.publicKey;
  const tokenAccountA = getAssociatedTokenAddressSync(
    mintAKeypair.publicKey,
    recipientPubkey
  );
  const tokenAccountB = getAssociatedTokenAddressSync(
    mintBKeypair.publicKey,
    recipientPubkey
  );

  const params: CreateTokenPairParams = {
    decimalsA,
    initialSupplyA,
    decimalsB,
    initialSupplyB,
  };

  const signature = await program.methods
    .createTokenPair(params)
    .accountsStrict({
      payer: payer.publicKey,
      mintA: mintAKeypair.publicKey,
      tokenAccountA,
      mintB: mintBKeypair.publicKey,
      tokenAccountB,
      recipient: recipientPubkey,
      tokenProgram: TOKEN_PROGRAM_ID,
      associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM_ID,
      systemProgram: SystemProgram.programId,
      rent: SYSVAR_RENT_PUBKEY,
    })
    .signers([payer, mintAKeypair, mintBKeypair])
    .rpc();

  return {
    mintA: mintAKeypair.publicKey,
    tokenAccountA,
    mintB: mintBKeypair.publicKey,
    tokenAccountB,
    signature,
  };
}

/**
 * Builds and executes an on-chain transaction to mint additional tokens from an existing
 * SPL Token Mint using the LeveragedPosition Anchor program's `mintToken` instruction.
 */
export async function mintSolToken(
  program: Program<any>,
  mintAuthority: Keypair,
  mint: PublicKey,
  destinationTokenAccount: PublicKey,
  amount: BN
): Promise<string> {
  const params: MintTokenParams = {
    amount,
  };

  const signature = await program.methods
    .mintToken(params)
    .accountsStrict({
      mintAuthority: mintAuthority.publicKey,
      mint,
      tokenAccount: destinationTokenAccount,
      tokenProgram: TOKEN_PROGRAM_ID,
    })
    .signers([mintAuthority])
    .rpc();

  return signature;
}
