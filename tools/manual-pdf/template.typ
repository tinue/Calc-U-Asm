// Pandoc template for md2pdf: only what pandoc's Typst output needs, the
// look itself is in style.typ.
#let divider() = block(above: 1.2em, below: 1.2em, line(length: 100%, stroke: 0.5pt + luma(210)))
#let horizontalrule = divider

// A Mermaid diagram. All diagrams are rendered at the same font size and
// scaled by the same factor, so their text matches; only a diagram too big
// for the page shrinks. `scale` / `width` come from a `%% pdf:` comment.
#let diagram-scale = 0.85
#let diagram-max-height = 60%
#let diagram(path, scale: none, width: none) = block(width: 100%, layout(avail => {
  let natural = measure(image(path))
  let w = if width != none { width * avail.width } else {
    natural.width * (if scale != none { scale } else { diagram-scale })
  }
  // cap at the text width and at a share of the page height
  let max-h = diagram-max-height * (page.height - 5cm)
  w = calc.min(w, avail.width, max-h * (natural.width / natural.height))
  align(center, image(path, width: w))
}))

// PDF metadata (title from metadata.lua, author from md2pdf).
#set document($if(title)$title: [$title$], $endif$$if(author)$author: ($for(author)$"$author$",$endfor$)$endif$)

$for(header-includes)$
$header-includes$
$endfor$
$body$
