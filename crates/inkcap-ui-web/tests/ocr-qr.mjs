import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const html = readFileSync(new URL('../src/assets/ocr.html', import.meta.url), 'utf8');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function panel(ocrOriginal, codes, links) {
  const messages = [];
  const controls = Object.fromEntries(Array.from(html.matchAll(/id="(\w+)"/g), m => [m[1], {}]));
  const { preview, source } = controls;
  preview.setSelectionRange = (start, end) => {
    preview.selectionStart = start;
    preview.selectionEnd = end;
  };
  source.add = option => { source.value ??= option.value; };
  function Option(label, value) { this.value = String(value); }
  const document = {
    getElementById: id => controls[id],
    addEventListener(name, handler) { this[name] = handler; },
  };
  const ipc = { postMessage: body => messages.push(JSON.parse(body)) };
  runInNewContext(script, { window: { ocrOriginal, codes, links, ipc }, document, Option, URL });
  return { ...controls, messages, document };
}

test('opening is explicit and sends only the selected index', () => {
  const text = '<script>bad()</script>\r\n  0042 ';
  const p = panel('原文  0123', [text, 'https://example.org'], [false, true]);
  assert.equal(p.preview.value, text);
  assert.equal(p.open.hidden, true);
  p.open.onclick();
  assert.deepEqual(p.messages, []);
  p.all.onclick();
  p.source.value = '1';
  p.source.onchange();
  assert.equal(p.open.hidden, false);
  assert.deepEqual(p.messages, [{ action: 'copy', text }]);
  p.open.onclick();
  assert.deepEqual(p.messages[1], { action: 'open', index: 1 });
  p.source.value = '-1';
  p.source.onchange();
  assert.equal(p.open.hidden, true);
  assert.equal(p.tools.hidden, false);
  p.numbers.onclick();
  assert.equal(p.preview.value, '0123');
  p.restore.onclick();
  assert.equal(p.preview.value, '原文  0123');
});

test('a QR-only result can be dismissed without copying or navigating', () => {
  const p = panel('', ['https://example.org'], [true]);
  assert.equal(p.tools.hidden, true);
  p.document.keydown({ key: 'Escape' });
  assert.deepEqual(p.messages, [{ action: 'close' }]);
});
