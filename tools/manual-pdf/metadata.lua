-- md2pdf: PDF title = the first level-1 heading (unless metadata sets one).
-- The heading itself stays in the document.
function Pandoc(doc)
  if doc.meta.title then return nil end
  for _, b in ipairs(doc.blocks) do
    if b.t == 'Header' and b.level == 1 then
      doc.meta.title = pandoc.MetaInlines(b.content)
      return doc
    end
  end
end
