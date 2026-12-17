"""Offline bounded document extraction. Executed inside the parser sandbox."""
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile


def docx():
    with zipfile.ZipFile("/input") as z:
        if len(z.infolist()) > 1024 or sum(i.file_size for i in z.infolist()) > 16777216:
            raise ValueError("archive limit")
        xml = z.read("word/document.xml")
    if b"<!DOCTYPE" in xml:
        raise ValueError("DTD")
    body = ET.fromstring(xml).find("{*}body")
    for section, block in enumerate(body, 1):
        print(f"[block {section}]")
        if block.tag.endswith("}tbl"):
            for row in block.findall("{*}tr"):
                print("\t".join("".join(c.itertext()) for c in row.findall("{*}tc")))
        else:
            print("".join(block.itertext()))


def pdf():
    info = subprocess.check_output(["pdfinfo", "/input"]).decode()
    pages = int(next(l.split()[1] for l in info.splitlines() if l.startswith("Pages:")))
    if not 1 <= pages <= 64:
        raise ValueError("page limit")
    for i in range(1, pages + 1):
        output = subprocess.run(
            ["pdftotext", "-layout", "-f", str(i), "-l", str(i), "/input", "-"],
            capture_output=True, check=False,
        )
        print(f"[page {i}]")
        if output.returncode or b"Syntax Error" in output.stderr:
            print("[page extraction failed, content unavailable]")
            continue
        page = output.stdout.decode().strip()
        print(page or "[no text, OCR required]")


if sys.argv[1] == "pdf":
    pdf()
else:
    docx()
