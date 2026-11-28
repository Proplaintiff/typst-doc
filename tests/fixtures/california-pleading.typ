// California pleading paper — converted from the supplied Word template.
// Compile: typst compile california-pleading.typ
// Edit the fields below, then replace the sample body near the end.
#let name = "YOUR NAME"
#let address = "Street Address"
#let city = "City, State, Zip"
#let phone = "Phone Number (with area code)"
#let fax = "if available"
#let email = "if available"
#let county = "SAN DIEGO"
#let plaintiff = "NAME OF PLAINTIFF(S)"
#let defendant = "NAME OF DEFENDANT(S)"
#let case-number = ""
#let document-title = "DOCUMENT TITLE (e.g., NOTICE OF MOTION AND MOTION FOR STRIKING PORTIONS OF COMPLAINT)"
#let footer-title = "INSERT DOCUMENT TITLE (e.g., MOTION TO STRIKE)"
#let hearing-date = "(date of hearing)"
#let hearing-time = "(time of hearing)"
#let hearing-dept = "(department number)"
#let judge = "(name of hearing judge)"
#let judge-dept = "(department number)"
#let action-filed = "(date)"
#let trial-date = "(Date or Unassigned)"
#let signed-date = datetime.today().display("[month repr:long] [day padding:none], [year]")

#set text(font: ("Times New Roman", "Liberation Serif"), size: 12pt, top-edge: "ascender", bottom-edge: "descender")
#set par(leading: 12pt, spacing: 12pt)

// Full-page background: fixed rules and 28 numbered positions, repeated.
#let pleading-paper = [
  #for x in (84.1pt, 86.4pt, 576.2pt) {
    place(top + left, dx: x, dy: 0pt, line(end: (0pt, 11in), stroke: 0.5pt))
  }
  #for n in range(1, 29) {
    place(top + left, dx: 42.85pt, dy: 80pt + (n - 1) * 24pt,
      box(width: 36pt, align(right, str(n))))
  }
]
#set page(
  paper: "us-letter",
  margin: (left: 90pt, right: 39.6pt, top: 72pt, bottom: 48pt),
  background: pleading-paper,
  footer-descent: 35%,
  footer: context [
    #set text(size: 10pt)
    #set par(leading: 0pt, spacing: 0pt)
    #align(center, counter(page).display("1"))
    #line(length: 100%, stroke: 0.5pt)
    #align(center, footer-title)
  ],
)

// First-page contact details, court heading and case caption.
#block(height: 168pt)[
  #set par(leading: 0pt, spacing: 0pt)
  #name \
  #address \
  #city \
  #phone \
  Fax Number: #fax \
  Email: #email
  #v(24pt)
  #name, IN PRO PER
]
#block(height: 72pt)[
  #align(center)[
    *SUPERIOR COURT OF THE STATE OF CALIFORNIA* \
    *FOR THE COUNTY OF #county*
  ]
]
#block(breakable: false)[
  #grid(
    columns: (1fr, 1fr),
    gutter: 0pt,
    block(width: 100%, height: 192pt, stroke: (right: 0.5pt, bottom: 0.5pt), inset: 5pt)[
      #set par(leading: 0pt, spacing: 0pt)
      #plaintiff
      #v(12pt)
      #align(right)[Plaintiff(s), #h(24pt)]
      #v(12pt)
      #h(12pt) vs.
      #v(12pt)
      #defendant
      #v(36pt)
      #align(right)[Defendant(s) #h(12pt)]
    ],
    block(width: 100%, inset: 5pt)[
      #set par(leading: 0pt, spacing: 0pt)
      Case No.: #case-number
      #v(12pt)
      #strong(document-title)
      #v(12pt)
      *Date: #hearing-date* \
      *TIME: #hearing-time* \
      *DEPT: #hearing-dept*
      #v(12pt)
      Judge: #judge \
      Dept: #judge-dept \
      Action Filed: #action-filed \
      Trial Date: #trial-date
    ],
  )
]
#v(24pt)

// Document body. Ordinary Typst paragraphs can flow across pages.
The text of your document begins here.

#block(breakable: false)[
  DATED: #signed-date
  #v(8pt)
  #align(right)[
    #block(width: 180pt)[
      #set par(leading: 0pt, spacing: 0pt)
      #text(size: 11pt, style: "italic")[Sign your name here in blue or black ink]
      #line(length: 100%, stroke: 0.5pt)
      #name \
      In ProPer
    ]
  ]
]
