import assert from 'node:assert/strict';
import { test } from 'node:test';
import { JSDOM } from 'jsdom';
import { bundle } from './preview.mjs';

const code = (await bundle(new URL('../src/update-view.ts', import.meta.url)))
  .replace(/export\s*\{\s*updateView\s*\};?/, 'window.updateView = updateView;');
// Runs the module inside the DOM so it sees that window's Element class.
const load = window => { window.eval(code); return window.updateView; };

test('reordered regions keep their nodes and typed input', async t => {
  const { window } = new JSDOM('<!doctype html><div id="app"></div>', { runScripts: 'outside-only' });
  t.after(() => window.close());
  const updateView = load(window);
  const root = window.document.getElementById('app');
  updateView(root, '<section id="a"><input></section><section id="b"><input></section>');
  const [a, b] = root.querySelectorAll('section');
  a.querySelector('input').value = 'typed a';
  b.querySelector('input').value = 'typed b';
  updateView(root, '<section id="b"><input></section><p>new</p><section id="a"><input></section>');
  assert.deepEqual([...root.children].map(node => node.id || node.localName), ['b', 'p', 'a']);
  assert.equal(root.querySelector('#a'), a);
  assert.equal(root.querySelector('#b'), b);
  assert.equal(a.querySelector('input').value, 'typed a');
  assert.equal(b.querySelector('input').value, 'typed b');
});

test('inserted siblings still leave later regions in place', async t => {
  const { window } = new JSDOM('<!doctype html><div id="app"></div>', { runScripts: 'outside-only' });
  t.after(() => window.close());
  const updateView = load(window);
  const root = window.document.getElementById('app');
  updateView(root, '<p>old</p><section id="a"></section>');
  const a = root.querySelector('#a');
  updateView(root, '<h2>new</h2><section id="a"></section>');
  assert.deepEqual([...root.children].map(node => node.id || node.localName), ['h2', 'a']);
  assert.equal(root.querySelector('#a'), a);
});
