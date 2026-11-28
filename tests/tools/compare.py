"""Compare text positions in Typst's PDF against a rendered DOCX.

Usage: python3 compare.py typst.pdf docx-rendered.pdf
Prints each text line with its vertical offset (docx - typst) in points.
Both PDFs must use the same fonts so bounding boxes are comparable.
"""
import re
import subprocess
import sys


def lines(pdf):
    html = subprocess.run(["pdftotext", "-bbox", pdf, "-"], capture_output=True, text=True).stdout
    pages = html.split("<page")[1:]
    out = []
    for page_no, page in enumerate(pages, 1):
        words = re.findall(
            r'<word xMin="([\d.]+)" yMin="([\d.]+)" xMax="([\d.]+)" yMax="([\d.]+)">([^<]*)</word>', page
        )
        rows = {}
        for x0, y0, x1, y1, w in words:
            key = (page_no, round(float(y1), 0))
            rows.setdefault(key, []).append((float(x0), float(y1), w))
        for (p, _), ws in rows.items():
            ws.sort()
            out.append((p, ws[0][1], ws[0][0], " ".join(w for _, _, w in ws)))
    return out


def main(typst_pdf, docx_pdf):
    a, b = lines(typst_pdf), lines(docx_pdf)
    worst = 0.0
    used = set()
    for p, y, x, text in sorted(a):
        best = None
        for i, (q, y2, x2, t2) in enumerate(b):
            if i in used or q != p:
                continue
            if t2 == text or (len(text) > 6 and (t2.startswith(text[:8]) or text.startswith(t2[:8]))):
                d = abs(y2 - y) + abs(x2 - x) * 0.01
                if best is None or d < best[0]:
                    best = (d, i, y2 - y, x2 - x)
        if best is None:
            print(f"p{p} {y:7.1f}  MISSING            {text[:60]}")
            continue
        used.add(best[1])
        worst = max(worst, abs(best[2]))
        print(f"p{p} {y:7.1f}  dy {best[2]:+6.2f}  dx {best[3]:+6.2f}  {text[:60]}")
    print(f"max |dy| = {worst:.2f}pt")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
