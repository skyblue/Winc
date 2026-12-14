const fs = require('node:fs');

const actions = [
  ['selection', '输出选中变量', 'ctrl+alt+i'],
  ['line', '输出当前行声明的变量', 'ctrl+alt+o'],
  ['comment', '注释全部日志', 'alt+shift+c'],
  ['uncomment', '取消注释全部日志', 'alt+shift+u'],
  ['delete', '删除全部日志', 'alt+shift+d'],
];

const manifest = {
  $schema: 'https://niox1337.github.io/winc-plugin-docs/schema/plugin.schema.json',
  id: 'turbo-console-log',
  name: 'Turbo Console Log',
  description: '为 JavaScript 和 TypeScript 插入和管理调试日志',
  version: '0.1.0',
  winc: '>=0.3.528',
  permissions: [{ kind: 'process', command: 'node' }],
  contributes: {
    commands: actions.map(([id, title]) => ({
      id, title: 'Turbo Console Log · ' + title,
      command: 'node',
      args: ['${plugin:dir}/log.cjs', id, '${file:name}',
        ...(['selection', 'line'].includes(id) ? ['${file:line}'] : []),
        ...(id === 'selection' ? ['${selection:text}'] : [])],
      in: 'background', save: 'none', stdin: 'document', output: 'replaceDocument',
      when: { extensions: ['js', 'jsx', 'ts', 'tsx', 'mjs', 'cjs', 'mts', 'cts'] },
    })),
    keybindings: actions.map(([command, , key]) => ({ command, key })),
    menus: [{ command: 'selection', where: ['selection'] }],
  },
};

fs.mkdirSync('dist', { recursive: true });
fs.writeFileSync('dist/plugin.json', JSON.stringify(manifest, null, 2) + '\n');
fs.copyFileSync('log.cjs', 'dist/log.cjs');
fs.copyFileSync(require.resolve('@babel/parser'), 'dist/parser.cjs');
fs.copyFileSync('node_modules/@babel/parser/LICENSE', 'dist/LICENSE-babel.txt');
