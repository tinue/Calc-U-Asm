; Instructions through the test CPU, local labels, and a cross-bank reference.
        .cpu    test8
        .bank   B08, number=8
        .org    0x4000
PROMPT: nop
.loop:  ld      a, (DATA)
        jr      .loop
DATA:   .dw     PROMPT.loop

        .bank   B09, number=9
        .org    0x4000
MAIN:   jp      PROMPT          ; warns: B08 shares these addresses
        ld      a, bank(PROMPT) ; no warning inside bank()
.loop:  jr      .loop
