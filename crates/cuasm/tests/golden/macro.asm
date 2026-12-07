; Macros (syntax §11): arguments, locals per expansion, nesting, a condition in a body, the listing and the
; debug info on the call line.
        .cpu    sc61860
        .org    0x8030
        .include "macro.inc"

START:  loadab  0x12, 0x34      ; A and B
        delay   3
        delay   1
        table   'A', "BC", lo(START)
        rtn
