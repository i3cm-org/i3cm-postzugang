#!/usr/bin/env python3
"""Schreibt ein minimales TLS-ClientHello mit SNI (Argument 1) auf stdout. Nur für pruefen.sh:
damit lässt sich der Ausgang prüfen, ohne ein Werkzeug mit TLS-Bibliothek im Image."""
import os, struct, sys
name = sys.argv[1].encode()
sni = struct.pack("!HBH", len(name) + 3, 0, len(name)) + name
ext = struct.pack("!HH", 0, len(sni)) + sni
ext += struct.pack("!HHH", 0x000a, 4, 2) + b"\x00\x17"            # supported_groups: secp256r1
ext += struct.pack("!HHH", 0x000d, 4, 2) + b"\x04\x01"            # signature_algorithms
suites = b"\xc0\x2f\x00\x9c"
body = b"\x03\x03" + os.urandom(32) + b"\x00" + struct.pack("!H", len(suites)) + suites + b"\x01\x00"
body += struct.pack("!H", len(ext)) + ext
hs = b"\x01" + struct.pack("!I", len(body))[1:] + body
sys.stdout.buffer.write(b"\x16\x03\x01" + struct.pack("!H", len(hs)) + hs)
