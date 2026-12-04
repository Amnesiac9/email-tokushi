#!/usr/bin/env python3
"""Run the real frontend in WebKitGTK (the engine the Linux app uses), offscreen.

Like driver.mjs, but in WebKitGTK 4.1 instead of Chromium, for what only
WebKit shows (selection painting, list markers, drag and drop quirks, CSS
support).  The page comes from Vite with mock.js injected; steps run in
order; screenshots go to --out.  Nothing appears on screen (an offscreen GTK
window), but GTK still needs the desktop's display to start.

    python3 .claude/skills/run-tokushi/webkit.py [options] [steps...]

Options: --out DIR (default $TMPDIR/tokushi-shots), --query '?rail',
         --size 1440x900, --scheme dark|light, --port 1440, --keep-server

Steps:   js:CODE      evaluate CODE, print its result (JSON for objects)
         click:CSS    document.querySelector(CSS).click()
         wait:MS      pause
         shot:NAME    save NAME.png (at the desktop's scale: 2x on HiDPI)

With no steps it saves mail.png.  Exits 1 when a step's JavaScript throws or
the page reports an uncaught error.
"""

import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import time

# Without these, WebKitGTK aborts with "GDK is not able to create a GL
# context" in an offscreen window; software rendering is enough for shots.
os.environ.setdefault('WEBKIT_DISABLE_DMABUF_RENDERER', '1')
os.environ.setdefault('WEBKIT_DISABLE_COMPOSITING_MODE', '1')
os.environ.setdefault('LIBGL_ALWAYS_SOFTWARE', '1')

import gi  # noqa: E402

gi.require_version('Gtk', '3.0')
gi.require_version('WebKit2', '4.1')
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, '..', '..', '..'))

# Uncaught errors are kept for the end (WebKitGTK 4.1 has no console signal).
ERROR_TRAP = """
window.__pageErrors = [];
addEventListener('error', e => __pageErrors.push(String(e.error?.stack || e.message)));
addEventListener('unhandledrejection', e => __pageErrors.push('unhandled rejection: ' + String(e.reason?.stack || e.reason)));
"""


def parse_args(argv):
    opts = {'out': os.path.join(tempfile.gettempdir(), 'tokushi-shots'), 'query': '', 'size': '1440x900',
            'scheme': 'dark', 'port': 1440, 'keep': False}
    steps = []
    it = iter(argv)
    for a in it:
        if a == '--keep-server':
            opts['keep'] = True
        elif a in ('--out', '--query', '--size', '--scheme', '--port'):
            opts[a[2:]] = next(it)
        else:
            steps.append(a)
    opts['port'] = int(opts['port'])
    return opts, steps or ['shot:mail']


def port_open(port):
    with socket.socket() as s:
        s.settimeout(0.3)
        return s.connect_ex(('127.0.0.1', port)) == 0


def start_vite(port):
    if port_open(port):
        return None
    vite = subprocess.Popen(['npx', 'vite', '--port', str(port), '--strictPort'], cwd=REPO,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    for _ in range(150):
        if port_open(port):
            print(f'started Vite on :{port} (pid {vite.pid})')
            return vite
        time.sleep(0.2)
    os.killpg(vite.pid, signal.SIGTERM)
    sys.exit(f'Vite did not start on :{port}')


def main():
    sys.stdout.reconfigure(line_buffering=True)
    opts, steps = parse_args(sys.argv[1:])
    os.makedirs(opts['out'], exist_ok=True)
    width, height = (int(n) for n in opts['size'].split('x'))
    vite = start_vite(opts['port'])
    failed = []

    # prefers-color-scheme follows the GTK theme: Adwaita, dark or not, so
    # the desktop's own theme (maybe a dark one) doesn't decide.
    settings = Gtk.Settings.get_default()
    settings.set_property('gtk-theme-name', 'Adwaita')
    settings.set_property('gtk-application-prefer-dark-theme', opts['scheme'] == 'dark')

    content = WebKit2.UserContentManager()
    for source in (ERROR_TRAP, open(os.path.join(HERE, 'mock.js')).read()):
        content.add_script(WebKit2.UserScript(source, WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                              WebKit2.UserScriptInjectionTime.START, None, None))
    view = WebKit2.WebView.new_with_user_content_manager(content)
    window = Gtk.OffscreenWindow()
    window.set_default_size(width, height)
    view.set_size_request(width, height)
    window.add(view)
    window.show_all()

    def evaluate(code, then):
        def done(v, result):
            try:
                value = v.evaluate_javascript_finish(result)
                then(value.to_json(0) if value and not value.is_undefined() else None, None)
            except GLib.Error as e:
                then(None, e.message)
        view.evaluate_javascript(code, -1, None, None, None, done)

    def finish():
        def report(errors, _):
            for e in json.loads(errors or '[]'):
                failed.append(f'page error: {e}')
            Gtk.main_quit()
        evaluate('window.__pageErrors', report)

    def run(i):
        if i >= len(steps):
            finish()
            return False
        kind, _, arg = steps[i].partition(':')
        if kind == 'wait':
            GLib.timeout_add(int(arg), lambda: run(i + 1))
        elif kind in ('js', 'click'):
            code = arg if kind == 'js' else f'document.querySelector({json.dumps(arg)}).click()'
            # eval keeps the value of the last statement; the catch keeps a
            # step's own error out of the page's error list.
            wrapped = (f'(() => {{ try {{ return eval({json.dumps(code)}); }} '
                       f'catch (e) {{ return {{ __stepError: String(e) }}; }} }})()')

            def done(value, error):
                step_error = value and json.loads(value)
                if isinstance(step_error, dict) and '__stepError' in step_error:
                    error = step_error['__stepError']
                if error:
                    failed.append(f'{steps[i]}: {error}')
                    print(f'error: {error}')
                elif value is not None:
                    print(value)
                run(i + 1)
            evaluate(wrapped, done)
        elif kind == 'shot':
            def saved(v, result):
                path = os.path.join(opts['out'], f'{arg}.png')
                v.get_snapshot_finish(result).write_to_png(path)
                print(f'screenshot {path}')
                run(i + 1)
            view.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, saved)
        else:
            failed.append(f'unknown step: {steps[i]}')
            finish()
        return False

    started = []

    def loaded(_view, event):
        if event == WebKit2.LoadEvent.FINISHED and not started:
            started.append(True)
            GLib.timeout_add(1500, lambda: run(0))  # the app's first load
    view.connect('load-changed', loaded)
    view.load_uri(f"http://localhost:{opts['port']}/{opts['query']}")

    def timeout():
        failed.append('timed out after 120 s')
        Gtk.main_quit()
    GLib.timeout_add_seconds(120, timeout)
    Gtk.main()

    if vite and not opts['keep']:
        os.killpg(vite.pid, signal.SIGTERM)
    elif vite:
        print(f"Vite left running on :{opts['port']} (pid {vite.pid}); stop it with: kill -- -{vite.pid}")
    for f in failed:
        print(f, file=sys.stderr)
    sys.exit(1 if failed else 0)


if __name__ == '__main__':
    main()
