// @vitest-environment jsdom
import { describe, it, expect } from 'vitest';
import {
  imgsToObjects,
  formatAttSize,
  makeAttachmentChip,
  arrayBufferToBase64,
} from './attachments';

describe('formatAttSize', () => {
  it('formats bytes, kilobytes, and megabytes', () => {
    expect(formatAttSize(0)).toBe('0 B');
    expect(formatAttSize(512)).toBe('512 B');
    expect(formatAttSize(1023)).toBe('1023 B');
    expect(formatAttSize(1024)).toBe('1 KB');
    expect(formatAttSize(2048)).toBe('2 KB');
    expect(formatAttSize(1024 * 1024)).toBe('1.0 MB');
    expect(formatAttSize(2.5 * 1024 * 1024)).toBe('2.5 MB');
  });
});

describe('makeAttachmentChip', () => {
  it('builds a non-editable chip span with cid, metadata, and formatted size', () => {
    const chip = makeAttachmentChip('cid-123', 'report.pdf', 2048, 'application/pdf');
    expect(chip.tagName).toBe('SPAN');
    expect(chip.className).toBe('jodd-att-chip');
    expect(chip.getAttribute('contenteditable')).toBe('false');
    expect(chip.getAttribute('data-jodd-cid')).toBe('cid-123');
    expect(chip.getAttribute('data-jodd-filename')).toBe('report.pdf');
    expect(chip.getAttribute('data-jodd-mime')).toBe('application/pdf');
    expect(chip.getAttribute('data-jodd-size')).toBe('2048');
    expect(chip.title).toBe('report.pdf (2 KB) — Click to download');
    expect(chip.querySelector('.jodd-att-name')?.textContent).toBe('report.pdf');
    expect(chip.querySelector('.jodd-att-size')?.textContent).toBe(' (2 KB)');
  });
});

describe('imgsToObjects', () => {
  it('converts inline data-jodd-cid images back to Apple attachment objects', () => {
    const html = '<div><img src="data:image/png;base64,AAA" data-jodd-cid="img-1" style="max-width: 100%;"></div>';
    expect(imgsToObjects(html)).toBe(
      '<div><object type="application/x-apple-msg-attachment" data="cid:img-1"></object></div>',
    );
  });

  it('leaves ordinary images without data-jodd-cid untouched', () => {
    const html = '<div><img src="https://example.com/a.png" alt="ok"></div>';
    expect(imgsToObjects(html)).toBe(html);
  });

  it('converts non-image attachment chips back to Apple attachment objects', () => {
    const chip = makeAttachmentChip('pdf-9', 'slides.pdf', 4096, 'application/pdf');
    const html = `<div>Before ${chip.outerHTML} After</div>`;
    expect(imgsToObjects(html)).toBe(
      '<div>Before <object type="application/x-apple-msg-attachment" data="cid:pdf-9"></object> After</div>',
    );
  });

  it('round-trips mixed inline images and chips together', () => {
    const chip = makeAttachmentChip('doc-2', 'spec.docx', 500, 'application/vnd.openxmlformats-officedocument.wordprocessingml.document');
    const html = `<div><img src="data:image/jpeg;base64,BBB" data-jodd-cid="pic-1">${chip.outerHTML}</div>`;
    expect(imgsToObjects(html)).toBe(
      '<div><object type="application/x-apple-msg-attachment" data="cid:pic-1"></object><object type="application/x-apple-msg-attachment" data="cid:doc-2"></object></div>',
    );
  });
});

describe('arrayBufferToBase64', () => {
  it('encodes ASCII and multi-chunk binary buffers accurately', () => {
    const hello = new TextEncoder().encode('Hello Jodd!');
    expect(arrayBufferToBase64(hello.buffer)).toBe(btoa('Hello Jodd!'));

    // Larger than the 0x8000 chunk size to exercise chunking loop.
    const big = new Uint8Array(0x8000 + 17);
    for (let i = 0; i < big.length; i++) big[i] = i & 0xff;
    const b64 = arrayBufferToBase64(big.buffer);
    const decoded = atob(b64);
    expect(decoded.length).toBe(big.length);
    expect(decoded.charCodeAt(0)).toBe(0);
    expect(decoded.charCodeAt(0x8000)).toBe(0);
    expect(decoded.charCodeAt(big.length - 1)).toBe((big.length - 1) & 0xff);
  });
});
