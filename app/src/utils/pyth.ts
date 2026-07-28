import { HermesClient } from "@pythnetwork/hermes-client";
import { PythPrice } from "../types";

// Public Hermes endpoint — replace with private provider for production
const DEFAULT_HERMES_URL = "https://hermes.pyth.network";

// ── Well-known Solana Mainnet feed IDs ──────────────────────────────────────
export const FEED_IDS = {
  SOL_USD:  "0xef0d8b6fda2ceba41da15d4095d1da392a0d2f8ed0c6c7bc0f4cfac8c280b56d",
  USDC_USD: "0xeaa020c61cc479712813461ce153894a96a6c00b21ed0cfc2798d1f9a9e9c94a",
  BTC_USD:  "0xe62df6c8b4a85fe1a67db44dc12de5db330f7ac66b72dc658afedf0f4a415b43",
  ETH_USD:  "0xff61491a931112ddf1bd8147cd1b641375f79f5825126d665480874634fd0ace",
  JUP_USD:  "0x0a0408d619e9380a26b4f18c3a72fe0e6bb28eb40c08a9eb3e71f1b5e4bb8101",
  BONK_USD: "0x72b021217ca3fe68922a19aaf990109cb9d84e9ad004b4d2025ad6f529314419",
};

export class PythClient {
  private hermes: HermesClient;

  constructor(hermesUrl: string = DEFAULT_HERMES_URL) {
    this.hermes = new HermesClient(hermesUrl, {});
  }

  /**
   * Fetch the latest price update binary proofs for the given feed IDs.
   * The binary data is what you post on-chain via PythSolanaReceiver.
   */
  async getLatestPriceUpdates(feedIds: string[]): Promise<{
    binaryData: string[];
    parsed: Map<string, PythPrice>;
  }> {
    const updates = await this.hermes.getLatestPriceUpdates(feedIds, {
      encoding: "base64",
    });

    if (!updates.binary?.data || updates.binary.data.length === 0) {
      throw new Error("Hermes returned empty price update data");
    }

    const parsed = new Map<string, PythPrice>();
    for (const feed of updates.parsed ?? []) {
      parsed.set(`0x${feed.id}`, {
        price:       BigInt(feed.price.price),
        conf:        BigInt(feed.price.conf),
        expo:        feed.price.expo,
        publishTime: feed.price.publish_time,
      });
    }

    return {
      binaryData: updates.binary.data,
      parsed,
    };
  }

  /**
   * Open a streaming SSE connection for real-time price updates.
   * Automatically reconnects on error with exponential backoff.
   */
  async streamPriceUpdates(
    feedIds: string[],
    onUpdate: (prices: Map<string, PythPrice>, binaryData: string[]) => Promise<void>,
    onError?: (err: Error) => void
  ): Promise<() => void> {
    let reconnectDelay = 1000;
    let stopped = false;
    let eventSource: any = null;

    const connect = async () => {
      if (stopped) return;

      try {
        eventSource = await (this.hermes as any).getStreamingPriceUpdates(feedIds);

        eventSource.onmessage = async (event: MessageEvent) => {
          try {
            const data = JSON.parse(event.data);
            const prices = new Map<string, PythPrice>();

            for (const feed of data.parsed ?? []) {
              prices.set(`0x${feed.id}`, {
                price:       BigInt(feed.price.price),
                conf:        BigInt(feed.price.conf),
                expo:        feed.price.expo,
                publishTime: feed.price.publish_time,
              });
            }

            const binaryData: string[] = data.binary?.data ?? [];
            await onUpdate(prices, binaryData);
            reconnectDelay = 1000; // reset on success
          } catch (err) {
            console.error("Error processing price update:", err);
          }
        };

        eventSource.onerror = async (err: Event) => {
          console.error("Hermes SSE error — reconnecting in", reconnectDelay, "ms");
          eventSource?.close();
          if (!stopped) {
            setTimeout(connect, reconnectDelay);
            reconnectDelay = Math.min(reconnectDelay * 2, 30_000);
          }
          onError?.(new Error("SSE connection error"));
        };
      } catch (err) {
        console.error("Failed to connect to Hermes:", err);
        if (!stopped) {
          setTimeout(connect, reconnectDelay);
          reconnectDelay = Math.min(reconnectDelay * 2, 30_000);
        }
      }
    };

    await connect();

    // Return a stop function
    return () => {
      stopped = true;
      eventSource?.close();
    };
  }

  /**
   * Parse price to a human-readable number.
   * price.price * 10^price.expo = actual price in USD
   */
  static toUsdPrice(price: PythPrice): number {
    return Number(price.price) * Math.pow(10, price.expo);
  }

  /**
   * Validate that a price is not stale (older than maxAgeSeconds).
   */
  static validateAge(price: PythPrice, maxAgeSeconds: number): boolean {
    const now = Math.floor(Date.now() / 1000);
    return now - price.publishTime <= maxAgeSeconds;
  }

  /**
   * Validate confidence interval — rejects if conf/price > maxRatioBps/10000.
   */
  static validateConfidence(price: PythPrice, maxRatioBps = 100): boolean {
    if (price.price === 0n) return false;
    const confRatioBps =
      (price.conf * 10_000n) / BigInt(Math.abs(Number(price.price)));
    return confRatioBps <= BigInt(maxRatioBps);
  }
}
