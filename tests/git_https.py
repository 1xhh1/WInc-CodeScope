"""Serve read-only temporary Git channels to Winc on loopback, with TLS verification."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import re
import shutil
import ssl
import subprocess
import tempfile
import threading


@contextmanager
def channels(fixture, env):
    """Only the test process trusts this disposable certificate. No system settings change."""
    with tempfile.TemporaryDirectory(prefix="codescope-https-") as folder:
        root = Path(folder)
        cert, key = root / "test.pem", root / "test.key"
        git_bin = Path(subprocess.check_output(["git", "--exec-path"], text=True).strip())
        openssl = git_bin.parent.parent / "bin/openssl.exe"
        if not openssl.is_file():
            openssl = shutil.which("openssl")
        if not openssl:
            raise RuntimeError("OpenSSL from Git for Windows required for HTTPS tests")
        config = root / "test.cnf"
        config.write_text("[req]\ndistinguished_name=dn\n[dn]\n", encoding="ascii")
        subprocess.run([openssl, "req", "-config", config, "-x509", "-newkey", "rsa:2048", "-nodes",
                        "-keyout", key, "-out", cert, "-days", "1", "-subj", "/CN=127.0.0.1",
                        "-addext", "subjectAltName=IP:127.0.0.1", "-addext", "basicConstraints=critical,CA:TRUE"], check=True, stderr=subprocess.PIPE)
        clean = {k: v for k, v in env.items() if not k.upper().startswith("GIT_")}
        clean.update(CODESCOPE_GIT=shutil.which("git"), GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0",
                     GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="http.sslBackend", GIT_CONFIG_VALUE_0="openssl",
                     NO_PROXY="127.0.0.1", GIT_SSL_CAINFO=str(cert), CODESCOPE_SERVER=folder)
        for channel in ("lite", "colors"):
            repo = root / f"{channel}.git"
            subprocess.run(["git", "clone", "--bare", "-q", fixture / channel, repo], env=clean, check=True)
            for name, value in (("uploadpack.allowFilter", "true"), ("uploadpack.allowAnySHA1InWant", "true")):
                subprocess.run(["git", "-C", repo, "config", name, value], env=clean, check=True)
            subprocess.run(["git", "-C", repo, "branch", "current", "main"], env=clean, check=True)
            subprocess.run(["git", "-C", repo, "update-ref", "refs/heads/main", "previous"], env=clean, check=True)

        requests = []
        class Server(BaseHTTPRequestHandler):
            def handle_git(self):
                path, _, query = self.path.partition("?")
                match = re.fullmatch(r"/(lite|colors)\.git/(info/refs|git-upload-pack)", path)
                if not match or (self.command, match[2], query) not in (
                    ("GET", "info/refs", "service=git-upload-pack"), ("POST", "git-upload-pack", "")
                ):
                    self.send_error(404)
                    return
                size = int(self.headers.get("Content-Length", 0))
                if not 0 <= size <= 1024 * 1024:
                    self.send_error(413)
                    return
                channel = match[1]
                current = (root / channel).exists()
                if current:
                    subprocess.run(["git", "-C", root / f"{channel}.git", "update-ref",
                                    "refs/heads/main", "refs/heads/current"], env=clean, check=True)
                data = self.rfile.read(size)
                requests.append((channel, current, self.command, b"filter blob:none" in data))
                cgi = dict(clean, GIT_PROJECT_ROOT=folder, GIT_HTTP_EXPORT_ALL="1",
                           REQUEST_METHOD=self.command, PATH_INFO=path, QUERY_STRING=query,
                           CONTENT_TYPE=self.headers.get("Content-Type", ""), CONTENT_LENGTH=str(size),
                           REMOTE_ADDR="127.0.0.1", HTTP_GIT_PROTOCOL=self.headers.get("Git-Protocol", ""))
                out = subprocess.run(["git", "http-backend"], cwd=root, env=cgi, input=data,
                                     stdout=subprocess.PIPE, check=True, timeout=30).stdout
                headers, body = out.split(b"\r\n\r\n", 1)
                self.send_response(200)
                for line in headers.decode("ascii").splitlines():
                    name, value = line.split(": ", 1)
                    self.send_header(name, value)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            do_GET = do_POST = handle_git

        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.load_cert_chain(cert, key)
        with ThreadingHTTPServer(("127.0.0.1", 0), Server) as server:
            server.socket = context.wrap_socket(server.socket, server_side=True)
            clean["CODESCOPE_HTTPS"] = f"https://127.0.0.1:{server.server_port}"
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                yield clean
            finally:
                server.shutdown()
                thread.join()
        for channel in ("lite", "colors"):
            assert (channel, False, "POST", False) in requests
            assert (channel, True, "POST", True) in requests, "expected native partial fetch"
            assert (channel, True, "POST", False) in requests
            print(channel, "verified HTTPS requests including partial fetch and installation",
                  sum(r[0] == channel for r in requests))
