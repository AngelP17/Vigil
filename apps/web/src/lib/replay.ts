/** The one verdict the backend sends when every stored audit entry was re-checked and matched. */
const VERIFIED = 'Valid Merkle path - data untampered';

export interface ReplayVerdict {
  verified: boolean;
  text: string;
}

/** Anything but that exact verdict, including a missing one, is not a pass. */
export function replayVerdict(replay: Record<string, unknown>): ReplayVerdict {
  const text = typeof replay.verification === 'string' ? replay.verification : 'No verdict returned';
  return { verified: text === VERIFIED, text };
}
