const test = require('node:test');
const assert = require('node:assert/strict');
const transform = require('./dist/log.cjs');

test('multiline TS declaration, CRLF, indentation and trailing comment', () => {
  const src = 'function f() {\r\n  const n: number = add(\r\n    1, 2\r\n  ); // sum\r\n}';
  const result = transform(src, 'line', 'a.ts', 2);
  assert.equal(result, src.replace('sum', 'sum\r\n  console.log("🚀 a.ts:2 ~ n:", n); // @turbo-log'));
  assert.equal(transform(result, 'delete', 'a.ts'), src);
});

test('selected member before JSX return in a callback', () => {
  const src = 'const View = () => {\n  return <p>{user?.name}</p>;\n};';
  assert.match(transform(src, 'selection', 'a.tsx', 2, 'user?.name'),
    /  console\.log\(.*?, user\?\.name\); .*\n  return/);
});

test('bulk actions preserve manual logs, template contents and EOF', () => {
  const src = 'console.log(123);\nconst s = `\nconsole.log("🚀 test", a); // @turbo-log\n`;\nconst a = 1';
  const logged = transform(src, 'line', 'a.js', 5);
  const commented = transform(logged, 'comment', 'a.js');
  assert.ok(commented.startsWith(src + '\n// console.log'));
  assert.equal(transform(commented, 'comment', 'a.js'), commented);
  assert.equal(transform(commented, 'uncomment', 'a.js'), logged);
  for (const text of [logged, commented]) assert.equal(transform(text, 'delete', 'a.js'), src);
});

test('reject ambiguous declarations, calls, property keys and unsafe positions', () => {
  assert.throws(() => transform('let a, b;', 'line', 'a.js', 1));
  for (const [src, value] of [['run();', 'run()'], ['obj.x;', 'x'], ['if (ok) run(x);', 'x'],
    ['const f = x => x;', 'x'], ['let a; let b;', 'a']]) {
    assert.throws(() => transform(src, 'selection', 'a.js', 1, value));
  }
});
