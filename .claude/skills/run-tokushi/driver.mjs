#!/usr/bin/env node
// Drive Tokushi's frontend in headless Chromium with the Tauri bridge mocked
// (mock.js), and take screenshots.  Starts Vite on --port if nothing is
// listening there, and stops it again at the end.
//
//   node .claude/skills/run-tokushi/driver.mjs [options] step...
//
// Options:  --out DIR        screenshots (default $TMPDIR/tokushi-shots)
//           --scheme dark|light   (default dark; the app follows it)
//           --size 1440x900
//           --query '?rail'  URL flags for mock.js (rail, autherror, empty)
//           --port 1440      Vite port (1420 is `npm run tauri dev`'s)
//           --keep-server    leave Vite running for the next run
//
// Steps (run in order):
//   shot:NAME | shot:NAME@x,y,w,h   screenshot (clip) to OUT/NAME.png
//   mail | calendar                 Ctrl+1 / Ctrl+2
//   view:day|workweek|week|month    calendar view button
//   click:SELECTOR | hover:SELECTOR Playwright selectors (css, :has-text(), >> nth=0)
//   rclick:SELECTOR                 right-click (context menus)
//   key:COMBO                       e.g. Control+Alt+4, Escape, Alt+ArrowRight
//   type:TEXT
//   wait:MS | wait:SELECTOR
//   eval:JS                         prints the JSON result
//   drag:SELECTOR@dx,dy             press on the element (its centre, or @x%,y%
//                                   with drag:SEL@dx,dy@px,py), move by dx,dy px, release
//   hold:SELECTOR@dx,dy             the same without releasing (screenshot the drag), then
//   release                         let go
//
// Exits 1 on an uncaught page error.  Console errors are printed too.

import { spawn } from 'node:child_process';
import { readFileSync, mkdirSync } from 'node:fs';
import { createRequire } from 'node:module';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';

const HERE = path.dirname(new URL(import.meta.url).pathname);
const REPO = path.resolve(HERE, '../../..');
// Playwright lives outside the repo (see SKILL.md → Prerequisites).
const TOOLS = process.env.TOKUSHI_RUN_HOME ?? path.join(os.homedir(), '.cache/tokushi-run');
process.env.PLAYWRIGHT_BROWSERS_PATH ??= path.join(TOOLS, 'browsers');

const opts = { out: path.join(os.tmpdir(), 'tokushi-shots'), scheme: 'dark', size: '1440x900', query: '', port: 1440, keep: false };
const steps = [];
const argv = process.argv.slice(2);
for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  if (a === '--out') opts.out = argv[++i];
  else if (a === '--scheme') opts.scheme = argv[++i];
  else if (a === '--size') opts.size = argv[++i];
  else if (a === '--query') opts.query = argv[++i];
  else if (a === '--port') opts.port = Number(argv[++i]);
  else if (a === '--keep-server') opts.keep = true;
  else if (a.startsWith('--')) throw new Error(`unknown option ${a}`);
  else steps.push(a);
}
if (!steps.length) steps.push('shot:mail', 'calendar', 'shot:calendar');

let chromium;
try {
  ({ chromium } = createRequire(path.join(TOOLS, 'package.json'))('playwright'));
} catch {
  console.error(`Playwright isn't installed in ${TOOLS}; see .claude/skills/run-tokushi/SKILL.md → Prerequisites.`);
  process.exit(2);
}

const listening = port => new Promise(resolve => {
  const s = net.connect(port, '127.0.0.1');
  s.once('connect', () => { s.end(); resolve(true); });
  s.once('error', () => resolve(false));
});

let vite = null;
if (!(await listening(opts.port))) {
  vite = spawn('npx', ['vite', '--port', String(opts.port), '--strictPort'], { cwd: REPO, detached: true, stdio: 'ignore' });
  for (let i = 0; i < 120 && !(await listening(opts.port)); i++) await new Promise(r => setTimeout(r, 250));
  if (!(await listening(opts.port))) throw new Error(`Vite didn't start on port ${opts.port}`);
  console.log(`started Vite on :${opts.port} (pid ${vite.pid})`);
}
const stopVite = () => {
  if (vite && !opts.keep) {
    try { process.kill(-vite.pid, 'SIGTERM'); } catch { /* already gone */ }
  } else if (vite) {
    console.log(`Vite left running on :${opts.port} (pid ${vite.pid}); stop it with: kill -- -${vite.pid}`);
    vite.unref();
  }
};

mkdirSync(opts.out, { recursive: true });
const [width, height] = opts.size.split('x').map(Number);
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width, height }, colorScheme: opts.scheme });
const pageErrors = [];
const consoleErrors = [];
page.on('pageerror', e => pageErrors.push(process.env.TOKUSHI_STACK ? e.stack : e.message));
page.on('console', m => { if (m.type() === 'error') consoleErrors.push(m.text()); });
await page.addInitScript(readFileSync(path.join(HERE, 'mock.js'), 'utf8'));

const VIEWS = { day: 'Day', workweek: 'Work week', week: 'Week', month: 'Month' };

try {
  await page.goto(`http://localhost:${opts.port}/${opts.query}`);
  await page.waitForSelector('.sidebar-toolbar', { timeout: 30_000 });
  await page.waitForTimeout(600); // folders and the list settle

  for (const step of steps) {
    const i = step.indexOf(':');
    const [cmd, arg] = i === -1 ? [step, ''] : [step.slice(0, i), step.slice(i + 1)];
    switch (cmd) {
      case 'shot': {
        const [name, clip] = arg.split('@');
        const file = path.join(opts.out, `${name || 'shot'}.png`);
        const box = clip ? (([x, y, w, h]) => ({ x, y, width: w, height: h }))(clip.split(',').map(Number)) : undefined;
        await page.screenshot({ path: file, clip: box });
        console.log(`screenshot ${file}`);
        break;
      }
      case 'mail':
      case 'calendar':
        await page.keyboard.press(cmd === 'mail' ? 'Control+1' : 'Control+2');
        if (cmd === 'calendar') await page.waitForSelector('.calendar-page');
        await page.waitForTimeout(400);
        break;
      case 'view':
        await page.click(`.view-btn:text-is("${VIEWS[arg] ?? arg}")`);
        await page.waitForTimeout(300);
        break;
      case 'click': await page.click(arg); await page.waitForTimeout(250); break;
      case 'rclick': await page.click(arg, { button: 'right' }); await page.waitForTimeout(250); break;
      case 'hover': await page.hover(arg); await page.waitForTimeout(150); break;
      case 'key': await page.keyboard.press(arg); await page.waitForTimeout(250); break;
      case 'type': await page.keyboard.type(arg); break;
      case 'wait':
        if (/^\d+$/.test(arg)) await page.waitForTimeout(Number(arg));
        else await page.waitForSelector(arg, { timeout: 10_000 });
        break;
      case 'eval': console.log(JSON.stringify(await page.evaluate(arg))); break;
      case 'drag':
      case 'hold': {
        const [sel, delta, grip] = arg.split('@');
        const [dx, dy] = delta.split(',').map(Number);
        const [px, py] = (grip ?? '50,50').split(',').map(Number);
        const box = await page.locator(sel).first().boundingBox();
        if (!box) throw new Error(`nothing to drag at ${sel}`);
        const x = box.x + (box.width * px) / 100;
        const y = box.y + (box.height * py) / 100;
        await page.mouse.move(x, y);
        await page.mouse.down();
        await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 5 });
        await page.mouse.move(x + dx, y + dy, { steps: 5 });
        if (cmd === 'drag') await page.mouse.up();
        await page.waitForTimeout(300);
        break;
      }
      case 'release': await page.mouse.up(); await page.waitForTimeout(300); break;
      default: throw new Error(`unknown step ${step}`);
    }
  }
} finally {
  if (consoleErrors.length) console.log('console errors:\n  ' + consoleErrors.join('\n  '));
  if (pageErrors.length) console.log('page errors:\n  ' + pageErrors.join('\n  '));
  await browser.close();
  stopVite();
}
process.exit(pageErrors.length ? 1 : 0);
