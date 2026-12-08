-- md2pdf: render ```mermaid blocks with mermaid-cli to PDF and embed them
-- with the template's #diagram(); make relative image paths absolute.
--
-- Optional size override inside a diagram (a Mermaid comment, so GitHub and
-- Mermaid ignore it):
--   %% pdf: scale=0.9      relative to natural size (default in template.typ)
--   %% pdf: width=60%      share of the text width

local mmdc = os.getenv('MD2PDF_MMDC')
local config = os.getenv('MD2PDF_MERMAID_CONFIG')
local tmp = os.getenv('MD2PDF_TMP')
local srcdir = os.getenv('MD2PDF_SRCDIR')
local n = 0

local function size_args(text)
  local args = {}
  local opts = text:match('%%%%%s*pdf:%s*([^\n]*)')
  if not opts then return '' end
  local scale = opts:match('scale%s*=%s*([%d.]+)')
  local width = opts:match('width%s*=%s*([%d.]+)%%')
  if scale then table.insert(args, 'scale: ' .. scale) end
  if width then table.insert(args, 'width: ' .. tonumber(width) / 100) end
  return #args > 0 and (', ' .. table.concat(args, ', ')) or ''
end

-- Typst has no jsonc highlighter; json is close enough.
local lang_alias = { jsonc = 'json', json5 = 'json' }

function CodeBlock(el)
  local alias = el.classes[1] and lang_alias[el.classes[1]]
  if alias then el.classes[1] = alias; return el end
  if not el.classes:includes('mermaid') then return nil end
  n = n + 1
  local src = string.format('%s/mermaid-%d.mmd', tmp, n)
  local out = string.format('%s/mermaid-%d.pdf', tmp, n)
  local f = io.open(src, 'w'); f:write(el.text); f:close()
  local puppeteer = os.getenv('MD2PDF_PUPPETEER')
  local p = (puppeteer and puppeteer ~= '') and string.format(" -p '%s'", puppeteer) or ''
  local ok = os.execute(string.format("'%s' -q -i '%s' -o '%s' -c '%s'%s", mmdc, src, out, config, p))
  if not ok then
    io.stderr:write('md2pdf: mermaid diagram ' .. n .. ' failed, kept as code\n')
    return nil
  end
  return pandoc.RawBlock('typst', string.format('#diagram("%s"%s)', out, size_args(el.text)))
end

function Image(el)
  if not el.src:match('^/') and not el.src:match('^%a+:') then
    el.src = srcdir .. '/' .. el.src
  end
  return el
end
