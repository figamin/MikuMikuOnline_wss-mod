#!/usr/bin/env python3
"""Simple static HTTP server for rust/web/ with correct WASM MIME type."""
import http.server
import os
import sys

os.chdir(os.path.dirname(os.path.abspath(__file__)))
port = int(sys.argv[1]) if len(sys.argv) > 1 else 8080

class Handler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "application/javascript",
        ".wgsl": "text/plain",
    }

print(f"Serving MikuMikuOnline Web client at http://127.0.0.1:{port}")
http.server.HTTPServer(("127.0.0.1", port), Handler).serve_forever()
