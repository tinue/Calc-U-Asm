; References for the editor (PLAN §11 M1e): uses of labels, locals, constants and macros across files, a forward
; reference, names in conditions and macro arguments, a macro body's parameters and locals, the include's file.
        .cpu    test8
        .include "refs.inc"
        .org    0x4000
START:  jp      LATER           ; a forward reference
.loop:  ld      a, (PORT)
        jr      .loop
        .if     PORT > 0x10     ; a name in a condition
        wait    COUNT, START.loop
        .endif
        .ifdef  LATER           ; not defined above: no reference
        nop
        .endif
COUNT   = 3
COUNT   = 3                     ; the same constant again: a use of the first
LATER:  wait    .tail, PORT     ; an argument that is a local of the caller
.tail:  nop
        .dw     hasbank(START), lo(LATER)
