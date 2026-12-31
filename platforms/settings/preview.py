"""在瀏覽器預覽設定頁。python3 platforms/settings/preview.py"""
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import shutil
import tempfile
import threading
import time
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent
UI = ROOT / 'ui'
GLASS = ROOT / 'sidebar'
PORT = int(os.environ.get('PREVIEW_PORT', '8765'))


def sample_settings(home):
    updater = Path.home() / 'Library/Input Methods/0c.app/Contents/MacOS/0c-update'
    env = dict(os.environ, HOME=str(home), XDG_RUNTIME_DIR=str(home / 'run'),
               XDG_DATA_HOME='', LOCALAPPDATA=str(home))
    result = subprocess.check_output([str(updater), 'settings', '-json'], env=env, cwd=home)
    return json.loads(result)


CLIENT_JS = ROOT / 'preview-client.js'
CLIENT = """
window.ZC_PREVIEW = SETTINGS_JSON;
PREVIEW_CLIENT
let revision = 'REVISION';
async function poll() {
  try {
    const next = await (await fetch('/revision')).text();
    if (next !== revision) {
      const page = document.querySelector('.nav[aria-current="page"]')?.dataset.page;
      const url = new URL(location.href);
      if (page) url.searchParams.set('page', page);
      location.replace(url);
      return;
    }
  } catch {}
  setTimeout(poll, 500);
}
poll();
"""


class Preview(SimpleHTTPRequestHandler):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(UI), **kwargs)

    def log_message(self, *args):
        pass

    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()

    def do_GET(self):
        path = urlsplit(self.path).path
        if path == '/revision':
            data = str(self.server.revision)
            mime = 'text/plain'
        elif path in ('/', '/index.html'):
            data = (UI / 'index.html').read_text().replace('</head>', '<script src="/preview.js"></script></head>')
            mime = 'text/html'
        elif path == '/preview.js':
            data = self.server.client.replace('PREVIEW_CLIENT', CLIENT_JS.read_text(encoding='utf-8')).replace('REVISION', str(self.server.revision))
            mime = 'text/javascript'
        else:
            return super().do_GET()
        payload = data.encode()
        self.send_response(200)
        self.send_header('Content-Type', mime + '; charset=utf-8')
        self.send_header('Content-Length', str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def snapshot():
    sources = [CLIENT_JS, GLASS / 'build.mjs', *GLASS.joinpath('src').rglob('*.ts*'),
               *GLASS.joinpath('src').glob('*.css'), *UI.iterdir()]
    return {p: p.stat().st_mtime_ns for p in sources if p.is_file()}


def update(changed):
    glass = any(GLASS in p.parents for p in changed)
    if glass:
        if (GLASS / 'node_modules').is_dir():
            subprocess.run(['npm', 'run', 'build'], cwd=GLASS, check=True)
        elif os.environ.get('GLASS_MODULES'):
            with tempfile.TemporaryDirectory() as tmp:
                project = Path(tmp) / 'glass'
                shutil.copytree(GLASS, project, ignore=shutil.ignore_patterns('node_modules'))
                (project / 'node_modules').symlink_to(os.environ['GLASS_MODULES'])
                (project.parent / 'ui').symlink_to(UI)
                subprocess.run(['node', str(project / 'build.mjs')], check=True)
        else:
            raise RuntimeError('請先執行 npm ci --prefix platforms/settings/sidebar')
    if any(p.parent == ROOT and p.suffix == '.css' for p in changed):
        # 使用與前端相同版本的 CLI，讓 Tailwind 可解析套件中的 theme.css。
        cache = Path.home() / '.npm/_npx'
        cli = next((p for p in cache.glob('*/node_modules/@tailwindcss/cli')
                    if json.loads((p / 'package.json').read_text())['version'] == '4.3.5'), None)
        if not cli:
            raise RuntimeError('請先執行 npx --yes @tailwindcss/cli@4.3.5 --help')
        with tempfile.TemporaryDirectory() as tmp:
            workspace = Path(tmp)
            (workspace / 'node_modules').symlink_to(cli.parents[1])
            (workspace / 'ui').mkdir()
            shutil.copyfile(UI / 'reset.css', workspace / 'ui/reset.css')
            for css in ROOT.glob('*.css'):
                shutil.copyfile(css, workspace / css.name)
            source = workspace / 'tailwind.css'
            source.write_text(source.read_text().replace('@source "./', '@source "' + str(ROOT) + '/'))
            subprocess.run(['node', str(cli / 'dist/index.mjs'), '-i', str(source),
                            '-o', 'ui/app.css', '--minify'], cwd=ROOT, check=True)


def main():
    with tempfile.TemporaryDirectory() as home:
        settings = sample_settings(Path(home))
    with ThreadingHTTPServer(('127.0.0.1', PORT), Preview) as server:
        server.client = CLIENT.replace('SETTINGS_JSON', json.dumps(settings))
        server.revision = time.time_ns()
        previous = snapshot()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        print(f'設定預覽 http://127.0.0.1:{PORT}/  （Ctrl+C 結束）', flush=True)
        while True:
            time.sleep(0.4)
            current = snapshot()
            if current == previous:
                continue
            changed = {p for p in current.keys() | previous.keys() if current.get(p) != previous.get(p)}
            previous = current
            try:
                update(changed)
            except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
                print(error, flush=True)
                continue
            previous = snapshot()
            server.revision += 1


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        pass
