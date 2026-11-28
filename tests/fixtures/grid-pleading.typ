// A pleading on an exact 24pt grid: every body line sits on a numbered line.
//
// The trick is to give every line a fixed height with length-based text
// edges instead of font metrics: 17pt above the baseline and 7pt below makes
// each line exactly 24pt tall, and zero leading keeps them on the grid.
// Single-spaced blocks use 12pt lines (half a grid step).

#let pitch = 24pt
#let lines-per-page = 28
#let first-line = 72pt   // top margin: line 1 starts here

#let double = (top-edge: 17pt, bottom-edge: -7pt)
#let single = (top-edge: 9pt, bottom-edge: -3pt)

#set text(font: "Times New Roman", size: 12pt, ..double)
#set par(leading: 0pt, spacing: 0pt, justify: true, first-line-indent: (amount: 0.5in, all: true))
#set heading(numbering: none)
#show heading: set text(size: 12pt)
#show heading: it => block(above: pitch, below: 0pt, text(weight: "bold", it.body))

#let rules = {
  for x in (72pt, 75pt) {
    place(top + left, dx: x, line(end: (0pt, 11in), stroke: 0.5pt))
  }
  place(top + left, dx: 8.5in - 36pt, line(end: (0pt, 11in), stroke: 0.5pt))
  for n in range(1, lines-per-page + 1) {
    // Baseline of line n: top of line + 17pt.
    place(top + left, dx: 40pt, dy: first-line + (n - 1) * pitch,
      box(width: 26pt, height: pitch, align(right, text(..double)[#n])))
  }
}

#set page(
  paper: "us-letter",
  margin: (left: 1.25in, right: 0.75in, top: first-line, bottom: 11in - first-line - lines-per-page * pitch),
  background: rules,
  footer: context {
    set text(size: 10pt, ..single)
    set par(first-line-indent: 0pt, justify: false)
    line(length: 100%, stroke: 0.5pt)
    align(center)[Page #counter(page).display() — PLAINTIFF'S OPPOSITION TO MOTION TO DISMISS]
  },
)

// Single-spaced blocks must occupy whole grid lines: fix the height to a
// multiple of the pitch so whatever follows lands back on a numbered line.
#block(height: 3 * pitch)[
  #set text(..single)
  #set par(first-line-indent: 0pt, justify: false)
  JANE ROE (SBN 123456) \
  ROE LAW GROUP \
  100 Main Street, Suite 200 \
  Springfield, CA 90000 \
  Attorney for Plaintiff
]

#v(pitch)
#align(center)[*UNITED STATES DISTRICT COURT*]
#align(center)[*CENTRAL DISTRICT OF CALIFORNIA*]

#table(
  columns: (1fr, 1fr),
  stroke: (x, y) => if x == 0 { (right: 0.5pt, bottom: 0.5pt) } else { none },
  inset: (x: 6pt, y: 0pt),
  [
    #set par(first-line-indent: 0pt, justify: false)
    JOHN DOE, \
    #h(2em) Plaintiff, \
    #h(1em) v. \
    ACME CORPORATION, \
    #h(2em) Defendant. \
  ],
  [
    #set par(first-line-indent: 0pt, justify: false)
    Case No. 2:26-cv-01234 \
    *PLAINTIFF'S OPPOSITION TO MOTION TO DISMISS* \
  ],
)

= Introduction

Defendant asks this Court to dismiss a complaint that pleads every element of each claim with particularity. The motion misreads the governing standard, ignores the well-pleaded facts, and should be denied in its entirety. The facts below are drawn from the complaint and must be accepted as true at this stage.

= Statement of Facts

+ Plaintiff purchased the product on January 5, 2026, relying on the representations printed on its packaging.
+ The product failed within two weeks of ordinary use, exactly as the complaint alleges, and Defendant refused to honor its written warranty.
+ Defendant knew of the defect from prior warranty claims, internal testing, and customer complaints, yet continued to sell the product without disclosure.

= Argument

To survive a motion to dismiss, a complaint must contain sufficient factual matter, accepted as true, to state a claim to relief that is plausible on its face. The complaint easily clears that bar. Each element is supported by specific factual allegations rather than labels or conclusions, and the reasonable inferences from those allegations must be drawn in Plaintiff's favor.

Defendant's remaining arguments go to the weight of the evidence, not the sufficiency of the pleading. Those disputes are for summary judgment or trial, not a motion under Rule 12. Even if the Court found any allegation wanting, leave to amend should be freely given because amendment would not be futile.

#pagebreak()

= Conclusion

For the foregoing reasons, the motion should be denied.

#v(pitch)
#block(breakable: false)[
  #set par(first-line-indent: 0pt, justify: false)
  Dated: March 1, 2026 #h(1fr) Respectfully submitted,

  #h(1fr) /s/ Jane Roe #h(1in)
]
