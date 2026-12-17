"""Document extraction and vision admission in the agent CLI."""

import subprocess
import zipfile
from pathlib import Path


class MediaCases:
    def test_docx(self):
        path = self.root / "table.docx"
        with zipfile.ZipFile(path, "w") as z:
            z.writestr(
                "word/document.xml",
                '<w:document xmlns:w="urn:test"><w:body>'
                "<w:tbl><w:tr><w:tc>A</w:tc><w:tc>B</w:tc></w:tr></w:tbl></w:body></w:document>",
            )
        row = self.call("attach", path)
        self.assertIn("A\tB", next(self.root.rglob(row["text"])).read_text())

    def test_pdf_pages_and_missing_vision(self):
        # A text page followed by a page without a text layer.
        stream = b"BT /F1 14 Tf 12 70 Td (Example) Tj ET"
        objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 200 200] >>",
            b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>",
            b"<< /Type /Page /Parent 2 0 R /Resources << >> >>",
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            b"<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream),
        ]
        data = bytearray(b"%PDF-1.4\n")
        offsets = bytearray(b"xref\n0 7\n0000000000 65535 f \n")
        for i, item in enumerate(objects, 1):
            offsets += b"%010d 00000 n \n" % len(data)
            data += b"%d 0 obj\n%s\nendobj\n" % (i, item)
        path = self.root / "table.pdf"
        trailer = b"trailer << /Size 7 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % len(
            data
        )
        path.write_bytes(data + offsets + trailer)
        row = self.call("attach", path)
        text = next(self.root.rglob(row["text"])).read_text()
        self.assertIn("[page 1]\nExample", text)
        self.assertIn("[page 2]\n[no text, OCR required]", text)
        self.assertEqual(row["document_mime"], "application/pdf")
        corrupt = self.root / "bad-page.pdf"
        # Same offsets and stream length. Poppler diagnoses an invalid operator.
        corrupt.write_bytes(path.read_bytes().replace(b"Example) Tj", b"Example) ZZ"))
        partial = self.call("attach", corrupt)
        damaged = next(self.root.rglob(partial["text"])).read_text()
        self.assertIn(
            "[page 1]\n[page extraction failed, content unavailable]", damaged
        )
        self.assertIn("[page 2]\n[no text, OCR required]", damaged)
        replay = self.root / "replay"
        replay.write_text("[]")
        image = Path("refs/vision/img/small100.png")
        if image.exists():
            p = subprocess.run(
                self.cmd("run", "--attach", image, "--replay", replay, "describe"),
                env=self.env,
                check=False,
                capture_output=True,
            )
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(b"--mmproj", p.stderr)
