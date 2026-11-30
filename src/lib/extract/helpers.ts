import type { LinkDiscovery } from '../types';

export type SecondaryLlmPolicy = 'auto' | 'ask' | 'off';

export type OfferedAction = {
  id: 'extract_new' | 'extract_append' | 'search_notes' | 'save_as_plain_note' | 'fetch_then_extract';
  available: boolean;
  unavailable_reason?: string | null;
};

export type InputAnalysis = {
  kind: { kind: 'empty' | 'url_only' | 'question' | 'short_text' | 'prose'; host_kind?: string; char_count?: number };
  evidence: string;
  actions: OfferedAction[];
};

export type LowConfidencePreview = {
  mode: string;
  account_id: string;
  target_uuid: string | null;
  destination_label: string | null;
  title: string;
  tags: string[];
  lessons_markdown: string;
  meta_lessons_markdown: string | null;
  confidence: string | null;
  source_text: string;
  title_override: string | null;
};

export type Destination = 'new' | 'existing';
export type SourceMode = 'paste' | 'existing';

export type DiscoveryState =
  | { status: 'loading'; requestId: string }
  | { status: 'done'; data: LinkDiscovery; showAll: boolean }
  | { status: 'error'; error: string };

export type RenderState =
  | { status: 'loading'; requestId: string }
  | { status: 'done'; title: string | null; words: number }
  | { status: 'error'; error: string };

const LOW_CONFIDENCE_PREFIX = 'LOW_CONFIDENCE_PREVIEW:';

/** Chunked Uint8Array -> base64 conversion (avoids call-stack overflow on large PDFs). */
export function bytesToBase64(bytes: Uint8Array): string {
  const chunks: string[] = [];
  for (let i = 0; i < bytes.length; i += 0x8000) {
    chunks.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)));
  }
  return btoa(chunks.join(''));
}

/** Parse a `LOW_CONFIDENCE_PREVIEW:{...}` backend error payload, or return null. */
export function parseLowConfidencePreview(msg: string): LowConfidencePreview | null {
  const lowIdx = msg.indexOf(LOW_CONFIDENCE_PREFIX);
  if (lowIdx === -1) return null;
  try {
    return JSON.parse(msg.slice(lowIdx + LOW_CONFIDENCE_PREFIX.length)) as LowConfidencePreview;
  } catch {
    return null;
  }
}

/** True when an invoke error represents a cancelled extraction/ingest. */
export function isCancelledError(msg: string): boolean {
  return msg === 'cancelled' || msg.endsWith(': cancelled');
}

/** Filter peeked link detail lines so anything already in `sourceText` is not added twice. */
export function buildLinkDetails(details: string[] | undefined, sourceText: string): string[] {
  return (details ?? []).filter((d) => !sourceText.includes(d));
}

/** Append unseen link detail lines beneath trimmed `sourceText`. */
export function appendDetailsToText(sourceText: string, details: string[]): string {
  return details.length ? `${sourceText.replace(/\s+$/, '')}\n${details.join('\n')}` : sourceText;
}

/** Unique per-call request ID for backend cancellation tracking. */
export function newRequestId(): string {
  return globalThis.crypto?.randomUUID?.() ?? `req-${Date.now()}-${Math.random()}`;
}
