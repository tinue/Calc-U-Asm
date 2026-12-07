; An include with a constant and a macro.
PORT    = 0x20
        .macro  wait    n, back
.again: ld      a, lo(n)
        jr      .again
        jp      back
        .endm
