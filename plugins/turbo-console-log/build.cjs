const fs = require('node:fs');

fs.mkdirSync('dist', { recursive: true });
for (const file of ['plugin.json', 'log.cjs', 'parser.cjs', 'LICENSE-babel.txt']) {
  fs.copyFileSync(file, 'dist/' + file);
}
