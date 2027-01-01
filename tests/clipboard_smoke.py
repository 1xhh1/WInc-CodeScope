"""Optional Windows integration test. Requires pywin32 and a non-interactive station.
Run as its own process. Never open, sample or modify the interactive clipboard.
"""
import os
import sys
import queue
import threading
import tempfile
import uuid
from pathlib import Path
import msvcrt
import subprocess

import ctypes
import win32clipboard as clipboard
import win32con as con
import win32event
import win32process
import win32service as station

from smoke import ROOT, Peer
from index_smoke import Harness, put, snapshot
from manual_smoke import panel
from reading_smoke import click, read, edit, prefix, show


def private_desktop():
    # CreateWindowStation(NULL) selects the current logon's noninteractive station.
    # Require a different station from the caller and never switch the visible desktop.
    name = lambda obj: station.GetUserObjectInformation(obj, 2)
    original = name(station.GetProcessWindowStation())
    isolated = station.CreateWindowStation(None, 0, con.GENERIC_ALL, None)
    target = name(isolated)
    if original.lower() == target.lower() or not target.startswith("Service-"):
        raise RuntimeError("No separate non-interactive window station")
    isolated.SetProcessWindowStation()
    desktop = station.CreateDesktop("CodeScope" + uuid.uuid4().hex, 0, con.GENERIC_ALL, None)
    desktop.SetThreadDesktop()
    if name(station.GetProcessWindowStation()) != target:
        raise RuntimeError("Station mismatch")
    return isolated, desktop, target + "\\" + name(desktop)


class DedicatedPeer(Peer):
    """Explicitly attach the real plugin process to the isolated station and desktop."""
    def __init__(self, command, desktop, base):
        self.messages = queue.Queue()
        reader, writer = os.pipe()
        output, child = os.pipe()
        info = win32process.STARTUPINFO()
        info.lpDesktop = desktop
        info.dwFlags = con.STARTF_USESTDHANDLES
        info.hStdInput = msvcrt.get_osfhandle(reader)
        info.hStdOutput = info.hStdError = msvcrt.get_osfhandle(child)
        for fd in [reader, child]:
            os.set_inheritable(fd, True)
        self.handle, thread, _, _ = win32process.CreateProcess(
            None, subprocess.list2cmdline(command), None, None, True,
            0x08000000, dict(os.environ, LOCALAPPDATA=str(base)), str(ROOT), info)
        thread.Close()
        os.close(reader)
        os.close(child)
        self.proc = self
        self.stdin = os.fdopen(writer, "wb")
        self.stdout = os.fdopen(output, "rb")
        threading.Thread(target=self.reader, daemon=True).start()

    def poll(self):
        return win32process.GetExitCodeProcess(self.handle)

    def close(self):
        self.stdin.close()
        if win32event.WaitForSingleObject(self.handle, 5000):
            win32process.TerminateProcess(self.handle, 1)
            raise AssertionError("plugin exit timeout")
        code = self.poll()
        self.handle.Close()
        self.stdout.close()
        assert code == 0, code


def test(command, desktop):
    with tempfile.TemporaryDirectory() as tmp:
        base, root = Path(tmp), Path(tmp) / "测试"
        path = put(root, "驱动.c", "int Run(void) { /* 测试 🛠 */ return 42; }\n")
        peer = DedicatedPeer(command, desktop, base)
        try:
            h = Harness(peer)
            h.send("winc/initialize", dict(protocol=1, locale="zh-CN", workspace=dict(path=str(root))))
            panel(h, snapshot(1, path, "Run"), "建立工程索引")
            click(h, "tab-analysis", "context")
            click(h, "context", "context-build")
            edit(h, "context-prompt", "解释这个函数 🔎")
            show(h, "context-build")
            seq = ctypes.windll.user32.GetClipboardSequenceNumber()
            h.click("context-build")
            read(h, path)
            h.take("winc/render", lambda _: prefix(h, "context-copy-"))
            assert ctypes.windll.user32.GetClipboardSequenceNumber() == seq
            content = "".join(x["text"] for x in prefix(h, "context-text-")[0]["children"])
            assert "解释这个函数 🔎" in content and "测试 🛠" in content
            expected = content.replace("\r\n", "\n").replace("\n", "\r\n")
            # A previous interrupted run may have left this exact fixture here.
            # Refuse any unrelated contents, even on the service station.
            clipboard.OpenClipboard()
            try:
                if ctypes.windll.user32.CountClipboardFormats():
                    if clipboard.GetClipboardData(con.CF_UNICODETEXT) != expected:
                        raise RuntimeError("Private clipboard already in use")
            finally:
                clipboard.CloseClipboard()
            btn = prefix(h, "context-copy-")[0]["id"]
            h.click(btn)
            h.take("winc/render", lambda _: "已复制" in h.screen)
            clipboard.OpenClipboard()
            try:
                result = clipboard.GetClipboardData(con.CF_UNICODETEXT)
                if result != expected:
                    raise AssertionError("Copied content differs from preview")
                clipboard.EmptyClipboard()
            finally:
                clipboard.CloseClipboard()
            seq = ctypes.windll.user32.GetClipboardSequenceNumber()
            click(h, "context-option-0", "context-build")
            h.click(btn)
            show(h, "context-build")
            assert ctypes.windll.user32.GetClipboardSequenceNumber() == seq
            h.send("winc/exit")
            print("PASS isolated UTF-16 clipboard round trip, Unicode, CRLF, stale action", command[1:])
        finally:
            peer.close()


if __name__ == "__main__":
    private, hidden, target = private_desktop()
    for args in [[], ["--editor-colors"]]:
        test([str(Path(sys.argv[1]).resolve()), *args], target)
