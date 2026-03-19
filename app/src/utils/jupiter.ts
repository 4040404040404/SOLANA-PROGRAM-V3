import {
  AddressLookupTableAccount,
  Connection,
  PublicKey,
  TransactionInstruction,
} from "@solana/web3.js";
import {
  JupiterQuoteResponse,
  JupiterSwapInstructions,
  SerializedInstruction,
} from "../types";

const JUPITER_QUOTE_API  = "https://api.jup.ag/swap/v1/quote";
const JUPITER_SWAP_API   = "https://api.jup.ag/swap/v1/swap-instructions";

/**
 * Fetch a swap quote from Jupiter's Metis API.
 * Always sets restrictIntermediateTokens=true and instructionVersion=V2.
 * maxAccounts defaults to 64 — reduce only if tx exceeds 1232 bytes.
 */
export async function fetchJupiterQuote(
  inputMint: PublicKey,
  outputMint: PublicKey,
  amountLamports: bigint,
  slippageBps: number,
  apiKey: string,
  maxAccounts = 64
): Promise<JupiterQuoteResponse> {
  const url =
    `${JUPITER_QUOTE_API}` +
    `?inputMint=${inputMint.toString()}` +
    `&outputMint=${outputMint.toString()}` +
    `&amount=${amountLamports.toString()}` +
    `&slippageBps=${slippageBps}` +
    `&restrictIntermediateTokens=true` +
    `&instructionVersion=V2` +
    `&maxAccounts=${maxAccounts}`;

  const res = await fetch(url, {
    headers: { "x-api-key": apiKey },
  });

  if (!res.ok) {
    const body = await res.text();
    throw new Error(`Jupiter /quote failed [${res.status}]: ${body}`);
  }

  const quote: JupiterQuoteResponse = await res.json();

  // Warn if price impact is high
  if (parseFloat(quote.priceImpactPct) > 1.0) {
    console.warn(
      `⚠️  High price impact: ${quote.priceImpactPct}% — consider reducing position size`
    );
  }

  return quote;
}

/**
 * Fetch swap instructions from Jupiter's /swap-instructions endpoint.
 * Returns the exact accounts and instruction data needed to build the tx.
 */
export async function fetchJupiterSwapInstructions(
  quote: JupiterQuoteResponse,
  userPublicKey: PublicKey,
  destinationTokenAccount: PublicKey,
  apiKey: string,
  wrapAndUnwrapSol = false
): Promise<JupiterSwapInstructions> {
  const body = {
    quoteResponse:          quote,
    userPublicKey:          userPublicKey.toString(),
    destinationTokenAccount: destinationTokenAccount.toString(),
    wrapAndUnwrapSol,
  };

  const res = await fetch(JUPITER_SWAP_API, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "x-api-key":    apiKey,
    },
    body: JSON.stringify(body),
  });

  if (!res.ok) {
    const text = await res.text();
    throw new Error(`Jupiter /swap-instructions failed [${res.status}]: ${text}`);
  }

  const instructions: JupiterSwapInstructions = await res.json();

  if ((instructions as any).error) {
    throw new Error(
      `Jupiter swap instructions error: ${(instructions as any).error}`
    );
  }

  return instructions;
}

/**
 * Deserialize a Jupiter SerializedInstruction into a TransactionInstruction.
 */
export function deserializeInstruction(
  ix: SerializedInstruction
): TransactionInstruction {
  return new TransactionInstruction({
    programId: new PublicKey(ix.programId),
    keys: ix.accounts.map((acc) => ({
      pubkey:     new PublicKey(acc.pubkey),
      isSigner:   acc.isSigner,
      isWritable: acc.isWritable,
    })),
    data: Buffer.from(ix.data, "base64"),
  });
}

/**
 * Load Address Lookup Table accounts from an array of base58 addresses.
 * These are needed to compile a V0 versioned transaction message.
 */
export async function loadAddressLookupTables(
  connection: Connection,
  addresses: string[]
): Promise<AddressLookupTableAccount[]> {
  if (addresses.length === 0) return [];

  const accountInfos = await connection.getMultipleAccountsInfo(
    addresses.map((a) => new PublicKey(a))
  );

  return accountInfos.reduce<AddressLookupTableAccount[]>((acc, info, i) => {
    if (info) {
      acc.push(
        new AddressLookupTableAccount({
          key:   new PublicKey(addresses[i]),
          state: AddressLookupTableAccount.deserialize(info.data),
        })
      );
    } else {
      console.warn(`⚠️  ALT not found: ${addresses[i]}`);
    }
    return acc;
  }, []);
}
