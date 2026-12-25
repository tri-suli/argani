// Serves the built office the way the office server will: the page at /, the build folder under /assets/.
// The only argument is the port.
import { readdirSync, readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { extname, join } from 'node:path';

const build = join(import.meta.dirname, '../../../public/build');
const types: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
};
const files = new Map(readdirSync(build).map((name) => [`/assets/${name}`, name]));
files.set('/', 'index.html');

createServer((request, response) => {
  const name = files.get(request.url ?? '');
  response.writeHead(name ? 200 : 404, {
    'Content-Security-Policy':
      "default-src 'self'; img-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
    'Content-Type': types[extname(name ?? '')] ?? 'text/plain',
  });
  response.end(name ? readFileSync(join(build, name)) : 'Not found');
}).listen(Number(process.argv[2]), '127.0.0.1');
