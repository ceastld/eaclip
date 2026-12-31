"""Opt-in Windows UI regression; run on an idle interactive desktop.

python tests/windows-favorites-text-input.py path/to/debug/cliphost-gpui.exe
The executable must be built from this checkout. Never uses the real profile or
clipboard; keys and clicks are sent only to the verified isolated HWND.
"""
import ctypes as c
from ctypes import wintypes as w
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
from urllib.request import Request, urlopen


def test(exe):
    u = c.windll.user32
    u.SetProcessDPIAware()
    u.GetForegroundWindow.restype = w.HWND
    u.WindowFromPoint.argtypes = [w.POINT]
    u.WindowFromPoint.restype = w.HWND
    u.GetAncestor.argtypes = [w.HWND, w.UINT]
    u.GetAncestor.restype = w.HWND
    u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    u.SetForegroundWindow.argtypes = [w.HWND]
    u.IsWindow.argtypes = [w.HWND]
    old_foreground = u.GetForegroundWindow()
    old_cursor = w.POINT()
    u.GetCursorPos(c.byref(old_cursor))

    tmp = Path(__file__).resolve().parent.parent / '.tmp'
    tmp.mkdir(exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix='favorites-keyboard-', dir=tmp))
    report_path = root / 'report.json'
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    proc = subprocess.Popen([str(exe), '--qa-keyboard-input', '--test-instance',
                             '--data-root', str(root), '--api-port', str(port),
                             '--report', str(report_path), '--exit-after-ms', '150000'])
    hwnd = None

    def wait_for(fn, desc, seconds=30):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if proc.poll() is not None:
                raise RuntimeError(f'QA process exited: {proc.returncode}; {root}')
            try:
                value = fn()
                if value:
                    return value
            except (OSError, ValueError, KeyError):
                pass
            time.sleep(.15)
        raise AssertionError(f'{desc}; see {report_path}')

    def report():
        return json.loads(report_path.read_text(encoding='utf-8'))

    def api(path, value=None):
        body = None if value is None else json.dumps(value).encode()
        req = Request(f'http://127.0.0.1:{port}{path}', data=body,
                      headers={'Content-Type': 'application/json'})
        with urlopen(req, timeout=2) as res:
            return json.load(res)

    def rpc(method, params=None):
        res = api('/api/rpc', {'id': method, 'method': method, 'params': params or {}})
        assert not res.get('error'), res
        return res['result']

    def draft():
        return report()['focus']['phraseDraft']

    def ensure_hwnd():
        pid = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(pid))
        assert pid.value == proc.pid, 'Refusing to interact with another window'

    def open_add_text():
        ensure_hwnd()
        rect = w.RECT()
        assert u.GetWindowRect(hwnd, c.byref(rect))
        scale = report()['scaleFactor']
        x = rect.right - round(25 * scale)
        y = rect.top + round(57 * scale)
        assert u.GetAncestor(u.WindowFromPoint(w.POINT(x, y)), 2) == hwnd
        u.SetCursorPos(x, y)
        u.mouse_event(2, 0, 0, 0, 0)
        u.mouse_event(4, 0, 0, 0, 0)
        wait_for(lambda: draft() and draft()['bodyFocused'] and u.GetForegroundWindow() == hwnd,
                 'The actual right-column Add Text button did not focus the editor')

    def key(vk, down=True):
        if down:
            ensure_hwnd()
            assert u.GetForegroundWindow() == hwnd, 'Refusing to type into another window'
        u.keybd_event(vk, 0, 0 if down else 2, 0)

    def type_digits(value):
        for digit in value:
            key(ord(digit))
            key(ord(digit), False)

    def folder_children(folder):
        return rpc('favor.tree.get')['childrenById'].get(folder, [])

    try:
        iso = wait_for(lambda: report().get('qaIsolation'), 'Keyboard QA did not start', 50)
        assert iso['pid'] == proc.pid and iso['isolated'] and iso['debug'] and iso['keyboardInput']
        assert Path(iso['dataRoot']).resolve() == root.resolve() and iso['apiPort'] == port
        assert not any(iso[k] for k in ('captureEnabled', 'globalHotkeysEnabled', 'verbRpcEnabled', 'outboundEnabled'))
        assert Path(api('/api/health/data-paths')['dataRoot']).resolve() == root.resolve()
        folder = rpc('favor.folder.create', {'title': 'Synthetic input QA'})['id']
        rpc('clip.config.update', {'clipListPhraseColumn': True, 'clipListPhraseFolderId': folder,
                                   'enableNoFocusMode': True})
        api('/api/clip/chrome', {'kind': 'mainHostCommand', 'command': 'openClipboard'})
        shown = wait_for(lambda: report() if report()['keyboard']['visible'] and
                         report()['keyboard']['noFocusSessionActive'] else None,
                         'Clipboard did not open in its original no-focus mode')
        hwnd = shown['keyboard']['hostHwnd']
        ensure_hwnd()
        assert folder_children(folder) == []
        open_add_text()
        type_digits('57391')
        entered = wait_for(lambda: draft() if draft()['bodyLength'] == 5 else None,
                           'Native digit keydowns were not converted into text')
        assert entered['bodyFocused'] and entered['titleLength'] == 0
        assert report()['query'] == shown['query'] and report()['selectedIds'] == shown['selectedIds']
        key(0x11)
        try:
            key(0x0D)
            key(0x0D, False)
        finally:
            # Always release the physical modifier key even if foreground changed.
            u.keybd_event(0x11, 0, 2, 0)
        children = wait_for(lambda: folder_children(folder), 'Ctrl+Enter did not save')
        assert len(children) == 1, children
        item = rpc('favor.item.get', {'id': children[0]})
        assert item['bodyText'] == '57391' and item['parentId'] == folder, item
        wait_for(lambda: draft() is None and not report()['windowState']['isClipboardEditing'],
                 'Save did not close the modal and restore list editing state')
        open_add_text()
        type_digits('123')
        wait_for(lambda: draft()['bodyLength'] == 3, 'Cancelled draft did not accept text')
        key(0x1B)
        key(0x1B, False)
        wait_for(lambda: draft() is None and not report()['windowState']['isClipboardEditing'],
                 'Escape did not close the draft and restore list editing state')
        assert folder_children(folder) == children, 'Escape unexpectedly wrote to favorites'
        # Explicit keyboard activation exits the no-focus session until the
        # next presentation. Verify a fresh presentation still opens no-focus.
        rpc('clip.window.hide')
        wait_for(lambda: not report()['keyboard']['visible'], 'Unable to hide QA clipboard')
        api('/api/clip/chrome', {'kind': 'mainHostCommand', 'command': 'openClipboard'})
        wait_for(lambda: report()['keyboard']['visible'] and report()['keyboard']['noFocusSessionActive'],
                 'Fresh presentation no longer uses no-focus mode')
        print(f'PASS: real Add Text, native digits, unchanged list, Ctrl+Enter save, Escape cancel, no-focus reopen; {root}')
    finally:
        if hwnd and u.GetForegroundWindow() == hwnd and old_foreground and u.IsWindow(old_foreground):
            u.SetForegroundWindow(old_foreground)
        u.SetCursorPos(old_cursor.x, old_cursor.y)
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == '__main__':
    assert sys.platform == 'win32', 'This is a Windows-only opt-in test'
    test(Path(sys.argv[1]).resolve(strict=True))
