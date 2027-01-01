// Run with node --test scripts/test-ocr.mjs. Exercise the embedded panel without a clipboard.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { runInNewContext } from 'node:vm';

const html = readFileSync(new URL('../crates/inkcap-ui-web/src/assets/ocr.html', import.meta.url), 'utf8');
const script = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function panel(ocrOriginal) {
  const messages = [];
  const elements = Object.fromEntries(Array.from(html.matchAll(/id="(\w+)"/g), match => [match[1], {}]));
  const { preview } = elements;
  preview.setSelectionRange = (start, end) => {
    preview.selectionStart = start;
    preview.selectionEnd = end;
    preview.onselect();
  };
  const document = {
    getElementById: id => elements[id],
    addEventListener(name, handler) { this[name] = handler; },
  };
  const ipc = { postMessage: body => messages.push(JSON.parse(body)) };
  runInNewContext(script, { window: { ocrOriginal, ipc }, document, URL });
  return { ...elements, document, messages };
}

test('merge mixed text without joining paragraphs or indented code', () => {
  const p = panel('中 文  OCR\nhello\nworld\n\n示\n例\n    if ok:\n\treturn 0');
  p.clean.onclick();
  p.merge.onclick();
  assert.equal(p.preview.value, '中文 OCR hello world\n\n示例\n    if ok:\n\treturn 0');
  assert.deepEqual(p.messages, []);
});

test('keep zeroes, copy a selection, and restore exact original after chained operations', () => {
  const raw = '订单 0042\r\nhttps://example.com/order/0007，www.example.com。';
  const p = panel(raw);
  p.urls.onclick();
  assert.equal(p.preview.value, 'https://example.com/order/0007\nwww.example.com');
  p.numbers.onclick();
  assert.equal(p.preview.value, '0007');
  p.preview.setSelectionRange(0, 3);
  p.selection.onclick();
  p.document.copy({ preventDefault() {} });
  p.restore.onclick();
  assert.equal(p.selection.disabled, true);
  p.all.onclick();
  assert.deepEqual(p.messages, [
    { action: 'copy', text: '000' },
    { action: 'copy', text: '000' },
    { action: 'copy', text: raw },
  ]);
});

test('empty extractions keep the preview and selection and explain the result', () => {
  const p = panel('hello  world');
  p.clean.onclick();
  p.preview.setSelectionRange(0, 5);
  for (const action of [p.numbers, p.urls]) {
    action.onclick();
    assert.match(p.status.textContent, /未找到/);
    assert.equal(p.preview.value, 'hello world');
    assert.equal(p.preview.selectionEnd, 5);
  }
  assert.deepEqual(p.messages, []);
});
