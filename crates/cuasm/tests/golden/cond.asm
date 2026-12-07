; golden: -D VARIANT=2 -D FLAG
; Conditional assembly (syntax §10): branches, nesting, -D with and without `?=`, an include.
        .cpu    none
        .org    0x100
SIZE    ?= 4
START:  .db     SIZE
        .if     VARIANT == 1
        .db     0x11
        .elif   VARIANT == 2
        .db     0x22
        .if     SIZE > 8
        .db     0x88
        .else
        .db     0x44
        .endif
        .else
        garbage that is never parsed @@
        .endif
        .ifdef  FLAG
        .db     'F'
        .endif
        .ifndef START
        .include "missing.inc"
        .endif
        .include "cond.inc"
        .db     0xEE
