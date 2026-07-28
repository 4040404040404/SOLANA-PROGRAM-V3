import * as anchor from "@coral-xyz/anchor";
import { Program, BN } from "@coral-xyz/anchor";
import {
  Keypair,
  PublicKey,
  SystemProgram,
  SYSVAR_RENT_PUBKEY,
} from "@solana/web3.js";
import {
  getAssociatedTokenAddressSync,
  getAccount,
  getMint,
  TOKEN_PROGRAM_ID,
  ASSOCIATED_TOKEN_PROGRAM_ID,
} from "@solana/spl-token";
import { assert } from "chai";
import { createSolToken, createSolTokenPair, mintSolToken } from "../app/src/instructions/createToken";

describe("create-token instruction test suite", () => {
  const provider = anchor.AnchorProvider.env();
  anchor.setProvider(provider);

  const program = anchor.workspace.LeveragedPosition as Program<any>;
  const payer = (provider.wallet as any).payer || Keypair.generate();

  it("can create a SOL token mint with initial supply", async () => {
    const mintKeypair = Keypair.generate();
    const decimals = 9;
    const initialSupply = new BN(100_000_000_000); // 100 tokens with 9 decimals

    const { mint, tokenAccount, signature } = await createSolToken(
      program,
      payer,
      mintKeypair,
      decimals,
      initialSupply,
      payer.publicKey
    );

    assert.isString(signature);

    // Verify Mint on-chain state
    const mintInfo = await getMint(provider.connection, mint);
    assert.equal(mintInfo.decimals, decimals);
    assert.isTrue(mintInfo.mintAuthority?.equals(payer.publicKey));
    assert.isTrue(mintInfo.freezeAuthority?.equals(payer.publicKey));
    assert.equal(mintInfo.supply.toString(), initialSupply.toString());

    // Verify Token Account on-chain state
    const tokenAccountInfo = await getAccount(provider.connection, tokenAccount);
    assert.isTrue(tokenAccountInfo.mint.equals(mint));
    assert.isTrue(tokenAccountInfo.owner.equals(payer.publicKey));
    assert.equal(tokenAccountInfo.amount.toString(), initialSupply.toString());
  });

  it("can mint additional tokens to an existing token account", async () => {
    const mintKeypair = Keypair.generate();
    const decimals = 6;
    const initialSupply = new BN(1_000_000); // 1 token with 6 decimals

    const { mint, tokenAccount } = await createSolToken(
      program,
      payer,
      mintKeypair,
      decimals,
      initialSupply,
      payer.publicKey
    );

    const additionalAmount = new BN(2_500_000); // 2.5 tokens
    await mintSolToken(
      program,
      payer,
      mint,
      tokenAccount,
      additionalAmount
    );

    const mintInfo = await getMint(provider.connection, mint);
    assert.equal(
      mintInfo.supply.toString(),
      initialSupply.add(additionalAmount).toString()
    );

    const tokenAccountInfo = await getAccount(provider.connection, tokenAccount);
    assert.equal(
      tokenAccountInfo.amount.toString(),
      initialSupply.add(additionalAmount).toString()
    );
  });

  it("can create a token mint with 0 initial supply", async () => {
    const mintKeypair = Keypair.generate();
    const decimals = 9;
    const initialSupply = new BN(0);

    const { mint, tokenAccount } = await createSolToken(
      program,
      payer,
      mintKeypair,
      decimals,
      initialSupply,
      payer.publicKey
    );

    const mintInfo = await getMint(provider.connection, mint);
    assert.equal(mintInfo.decimals, 9);
    assert.equal(mintInfo.supply.toString(), "0");

    const tokenAccountInfo = await getAccount(provider.connection, tokenAccount);
    assert.equal(tokenAccountInfo.amount.toString(), "0");
  });

  it("can create a token pair (Target + Collateral) in a single transaction", async () => {
    const mintAKeypair = Keypair.generate();
    const mintBKeypair = Keypair.generate();
    const decimalsA = 9;
    const decimalsB = 6;
    const initialSupplyA = new BN(500_000_000_000); // 500 tokens (9 dec)
    const initialSupplyB = new BN(10_000_000_000);  // 10,000 tokens (6 dec)

    const { mintA, tokenAccountA, mintB, tokenAccountB, signature } =
      await createSolTokenPair(
        program,
        payer,
        mintAKeypair,
        mintBKeypair,
        decimalsA,
        initialSupplyA,
        decimalsB,
        initialSupplyB,
        payer.publicKey
      );

    assert.isString(signature);

    // Verify Mint A (Target)
    const mintAInfo = await getMint(provider.connection, mintA);
    assert.equal(mintAInfo.decimals, decimalsA);
    assert.equal(mintAInfo.supply.toString(), initialSupplyA.toString());
    const ataAInfo = await getAccount(provider.connection, tokenAccountA);
    assert.equal(ataAInfo.amount.toString(), initialSupplyA.toString());

    // Verify Mint B (Collateral)
    const mintBInfo = await getMint(provider.connection, mintB);
    assert.equal(mintBInfo.decimals, decimalsB);
    assert.equal(mintBInfo.supply.toString(), initialSupplyB.toString());
    const ataBInfo = await getAccount(provider.connection, tokenAccountB);
    assert.equal(ataBInfo.amount.toString(), initialSupplyB.toString());
  });
});
