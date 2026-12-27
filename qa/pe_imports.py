#!/usr/bin/env python3
"""检查 PE 导入表：发布 exe 只应依赖 Windows 系统 DLL（静态 CRT 时不应出现 VCRUNTIME/MSVCP/ucrtbase）。"""
import sys, os
import pefile

def main(path):
    pe = pefile.PE(path)
    imports = []
    for entry in getattr(pe, "DIRECTORY_ENTRY_IMPORT", []):
        imports.append(entry.dll.decode("ascii", "replace"))
    bad = [d for d in imports if d.lower().startswith(("vcruntime", "msvcp", "api-ms-win-crt", "ucrtbase", "python", "node"))]
    print("file:", path)
    print("size_bytes:", os.path.getsize(path))
    print("machine: 0x%04x (0x8664=x64)" % pe.FILE_HEADER.Machine)
    print("imports:", ", ".join(sorted(imports)))
    print("non-system / dynamic-CRT imports:", bad if bad else "NONE")
    if pe.FILE_HEADER.Machine != 0x8664:
        print("FAIL: not x64"); return 1
    if bad:
        print("FAIL: dynamic runtime import present"); return 1
    print("PASS: only Windows system DLL imports")
    return 0

if __name__ == "__main__":
    if len(sys.argv) != 2:
        print("usage: python qa/pe_imports.py <wangke.exe>"); sys.exit(2)
    sys.exit(main(sys.argv[1]))
