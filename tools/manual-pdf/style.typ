// The look of the manual's PDF (from md2pdf; the fonts fall back to what a Linux runner has).
#set page(paper: "a4", margin: (x: 2.2cm, y: 2.4cm),
  numbering: "1", number-align: center)
#set text(font: ("Charter", "Libertinus Serif"), size: 10.5pt, lang: "en")
#set par(justify: false, leading: 0.58em, spacing: 1.0em)
#show heading: set text(font: ("Helvetica Neue", "DejaVu Sans"), weight: "bold")
#show heading.where(level: 1): set text(size: 22pt)
#show heading.where(level: 2): it => { v(0.8em); text(size: 15pt, it); v(0.2em) }
#show heading.where(level: 3): set text(size: 12pt)
#show raw: set text(font: ("JetBrainsMonoNL NF", "JetBrains Mono", "DejaVu Sans Mono"), size: 8.6pt)
// A code block wider than the page (a listing, a message) shrinks to fit rather than wrap its lines.
#show raw.where(block: true): it => block(fill: luma(246), inset: 8pt, radius: 3pt,
  width: 100%, stroke: 0.5pt + luma(220), layout(avail => {
    let natural = measure(it).width
    if natural > avail.width { scale(avail.width / natural * 100%, origin: top + left, reflow: true, it) } else { it }
  }))
#show raw.where(block: false): it => box(fill: luma(242), inset: (x: 2pt), outset: (y: 2pt), radius: 2pt, it)
#set table(stroke: 0.5pt + luma(200), inset: 5pt, align: left + top)
#show table.cell.where(y: 0): set text(weight: "bold")
#show table: set align(left + top)
#show table: set par(justify: false)
#show table: set text(size: 9.5pt)
#show link: set text(fill: rgb("#1a5fb4"))
#show image: it => align(center, it)
#show line: set line(stroke: 0.5pt + luma(200))
#show quote.where(block: true): it => block(inset: (left: 10pt, y: 4pt), stroke: (left: 2pt + luma(200)),
  text(fill: luma(80), it.body))
#show figure: set block(breakable: true)
