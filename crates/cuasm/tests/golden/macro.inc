; Macro definitions in an include.
        .macro  loadab  a_val, b_val
        lia     a_val
        lib     b_val
        .endm

        .macro  delay   n
        .if     n > 1
        lii     n - 1
.loop:  decb
        jrnzm   .loop
        .else
        nopw
        .endif
        .endm

        .macro  table   k, s, v
        .db     k, s
        .dw     v
        .endm
