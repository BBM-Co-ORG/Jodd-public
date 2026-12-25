import { describe, it, expect } from 'vitest';
import {
  bytesToBase64,
  parseLowConfidencePreview,
  isCancelledError,
  buildLinkDetails,
  appendDetailsToText,
  newRequestId,
  type LowConfidencePreview,
} from './helpers';
import { tvErrorLine, type TvRow } from '../tvs';
import { closedName } from '../ingestSources';

describe('extract/helpers', () => {
  it('bytesToBase64 encodes small and multi-chunk buffers identically to btoa', () => {
    const small = new TextEncoder().encode('Hello Jodd!');
    expect(bytesToBase64(small)).toBe(btoa('Hello Jodd!'));

    // Larger than one 0x8000 chunk to exercise the loop boundary.
    const big = new Uint8Array(0x8000 + 25);
    for (let i = 0; i < big.length; i++) big[i] = i % 256;
    const encoded = bytesToBase64(big);
    const decoded = atob(encoded);
    expect(decoded.length).toBe(big.length);
    expect(decoded.charCodeAt(0)).toBe(0);
    expect(decoded.charCodeAt(0x8000)).toBe(0);
    expect(decoded.charCodeAt(0x8000 + 24)).toBe(24);
  });

  it('parseLowConfidencePreview extracts valid payload and returns null otherwise', () => {
    const sample: LowConfidencePreview = {
      mode: 'extract',
      account_id: 'gmail:a@b.com',
      target_uuid: null,
      destination_label: 'Notes/Inbox',
      title: 'Draft title',
      tags: ['rust', 'notes'],
      lessons_markdown: '## Point 1\nBody',
      meta_lessons_markdown: null,
      confidence: 'low',
      source_text: 'raw',
      title_override: null,
    };
    expect(parseLowConfidencePreview(`error: LOW_CONFIDENCE_PREVIEW:${JSON.stringify(sample)}`)).toEqual(sample);
    expect(parseLowConfidencePreview('plain error message')).toBeNull();
    expect(parseLowConfidencePreview('LOW_CONFIDENCE_PREVIEW:{not json')).toBeNull();
  });

  it('isCancelledError matches bare and prefixed cancelled errors only', () => {
    expect(isCancelledError('cancelled')).toBe(true);
    expect(isCancelledError('ingest: cancelled')).toBe(true);
    expect(isCancelledError('cancelled later')).toBe(false);
    expect(isCancelledError('timeout')).toBe(false);
  });

  it('buildLinkDetails drops lines already present in sourceText', () => {
    const src = 'https://youtu.be/abc\nChannel: Acme';
    expect(buildLinkDetails(['Channel: Acme', 'Length: 10:00'], src)).toEqual(['Length: 10:00']);
    expect(buildLinkDetails(undefined, src)).toEqual([]);
  });

  it('appendDetailsToText trims trailing whitespace before appending details', () => {
    expect(appendDetailsToText('https://youtu.be/abc   \n\n', ['Channel: Acme', 'Length: 10:00']))
      .toBe('https://youtu.be/abc\nChannel: Acme\nLength: 10:00');
    expect(appendDetailsToText('https://youtu.be/abc  ', [])).toBe('https://youtu.be/abc  ');
  });

  it('newRequestId produces distinct non-empty IDs', () => {
    const a = newRequestId();
    const b = newRequestId();
    expect(a.length).toBeGreaterThan(0);
    expect(a).not.toBe(b);
  });
});

describe('tvErrorLine', () => {
  const tv = (label: string): TvRow => ({
    tv_id: label,
    label,
    model: null,
    is_default: true,
    needs_repair: false,
    last_status: 'online',
  });

  it('maps known error codes and falls back cleanly', () => {
    expect(tvErrorLine({ code: 'no_tvs' }, [])).toBe('No TV is linked — link one in Settings › Share to Jodd.');
    expect(tvErrorLine({ code: 'nothing_playing' }, [tv('Living room')])).toBe('Nothing is playing on Living room.');
    expect(tvErrorLine({ code: 'nothing_playing' }, [tv('A'), tv('B')])).toBe('Nothing is playing on your TVs.');
    expect(tvErrorLine({ code: 'needs_repair', label: 'Bedroom' }, [])).toBe('Bedroom needs re-pairing — open Settings.');
    expect(tvErrorLine({ code: 'needs_repair' }, [])).toBe('Your TV needs re-pairing — open Settings.');
    expect(tvErrorLine({ code: 'network' }, [])).toBe('Couldn’t reach your TV — check the connection.');
    expect(tvErrorLine({ code: 'cancelled' }, [])).toBe('Stopped asking your TV.');
    expect(tvErrorLine(null, [])).toBe('Couldn’t ask your TV.');
  });
});

describe('closedName', () => {
  it('calls web sources Reddit and delegates other kinds to sourceKindLabel', () => {
    expect(closedName({ kind: 'web' })).toBe('Reddit');
    expect(closedName({ kind: 'facebook' })).toBe('Facebook');
    expect(closedName({ kind: 'instagram' })).toBe('Instagram');
  });
});
