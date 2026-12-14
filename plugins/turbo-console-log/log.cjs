const { parse } = require('./parser.cjs');
const { readFileSync } = require('node:fs');

function walk(node, visit, parent) {
  if (!node?.type) return;
  if (visit(node, parent) === false) return;
  for (const value of Object.values(node)) {
    if (Array.isArray(value)) {
      for (const child of value) walk(child, visit, node);
    } else if (value?.type) {
      walk(value, visit, node);
    }
  }
}

function updateLogs(source, comments, action) {
  const lines = source.match(/[^\n]*\n|[^\n]+$/g) || [];
  for (const comment of comments) {
    if (comment.type !== 'CommentLine') continue;
    const index = comment.loc.start.line - 1;
    const line = lines[index];
    const match = /^(\s*)(\/\/ )?(console\.log\(["']🚀 .*\);? *\/\/ @turbo-log[ \t]*)(\r?\n)?$/u.exec(line);
    if (!match) continue;
    const [, indent, disabled, log, ending = ''] = match;
    if (comment.start !== comment.end - comment.value.length - 2) continue;
    if (disabled ? comment.loc.start.column !== indent.length : comment.value.trim() !== '@turbo-log') continue;
    if (action === 'delete') {
      lines[index] = '';
      if (!ending && index > 0) lines[index - 1] = lines[index - 1].replace(/\r?\n$/, '');
    }
    if (action === 'comment' && !disabled) lines[index] = indent + '// ' + log + ending;
    if (action === 'uncomment' && disabled) lines[index] = indent + log + ending;
  }
  return lines.join('');
}

function insert(source, program, name, line, selection) {
  const selected = selection?.trim();
  if (selection !== undefined && !/^(?:this|[$_\p{ID_Start}][$\p{ID_Continue}]*)(?:(?:\?\.|\.)[$_\p{ID_Start}][$\p{ID_Continue}]*)*$/u.test(selected || '')) {
    throw Error('请选择一个变量或属性路径，例如 user.name');
  }

  const candidates = [];
  walk(program, (statement, parent) => {
    if (!['Program', 'BlockStatement'].includes(parent?.type) || !parent.body.includes(statement)) return;
    if (line < statement.loc.start.line || line > statement.loc.end.line) return;
    const node = statement.type === 'ExportNamedDeclaration' ? statement.declaration : statement;
    if (!node || node.declare) return;
    const declarations = node.type === 'VariableDeclaration' ? node.declarations : [];
    if (!selected) {
      for (const decl of declarations) {
        if (decl.id.type === 'Identifier' && decl.id.loc.start.line === line) {
          candidates.push({ statement, value: decl.id.name });
        }
      }
      return;
    }
    if (!['VariableDeclaration', 'ExpressionStatement', 'ReturnStatement', 'ThrowStatement'].includes(node.type)) return;
    walk(node, (part, owner) => {
      if (/Function|Method|Class/.test(part.type) || part.type.startsWith('TS') && !part.expression) return false;
      if (owner?.property === part && !owner.computed) return;
      if (owner?.key === part && !owner.computed && !owner.shorthand) return;
      if (part.loc.start.line !== line || !['Identifier', 'MemberExpression', 'OptionalMemberExpression', 'ThisExpression'].includes(part.type)) return;
      if (source.slice(part.start, part.end) === selected) candidates.push({ statement, value: selected });
    });
  });

  if (!candidates.length || (!selected && candidates.length !== 1)) {
    throw Error('无法确定插入位置，请在独立语句中选中变量');
  }
  // Prefer a nested statement over its enclosing callback declaration.
  const { statement, value } = candidates.sort((a, b) =>
    (a.statement.end - a.statement.start) - (b.statement.end - b.statement.start))[0];
  const start = source.lastIndexOf('\n', statement.start - 1) + 1;
  const indent = source.slice(start, statement.start);
  const newline = source.indexOf('\n', statement.end);
  const end = newline < 0 ? source.length : newline;
  const tail = source.slice(statement.end, end);
  if (!/^\s*$/.test(indent) || !/^\s*(?:\/\/.*)?\r?$/.test(tail)) {
    throw Error('请将语句独立成行');
  }
  const eol = source.includes('\r\n') ? '\r\n' : '\n';
  const before = ['ReturnStatement', 'ThrowStatement'].includes(statement.type);
  const position = before ? start : end - Number(tail.endsWith('\r'));
  const label = JSON.stringify('🚀 ' + name + ':' + line + ' ~ ' + value + ':');
  const log = indent + 'console.log(' + label + ', ' + value + '); // @turbo-log';
  return source.slice(0, position) + (before ? log + eol : eol + log) + source.slice(position);
}

function transform(source, action, name, line, selection) {
  const plugins = ['decorators-legacy'];
  if (/\.[cm]?tsx?$/i.test(name)) plugins.push('typescript');
  if (/\.(?:[cm]?js|jsx|tsx)$/i.test(name)) plugins.push('jsx');
  const options = { sourceType: 'unambiguous', plugins, attachComment: false };
  const ast = parse(source, options);
  const result = ['line', 'selection'].includes(action)
    ? insert(source, ast.program, name, line, selection)
    : updateLogs(source, ast.comments, action);
  parse(result, options);
  return result;
}

if (require.main === module) {
  const [, , action, name, line, selection] = process.argv;
  try {
    process.stdout.write(transform(readFileSync(0, 'utf8'), action, name, Number(line), selection));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}

module.exports = transform;
