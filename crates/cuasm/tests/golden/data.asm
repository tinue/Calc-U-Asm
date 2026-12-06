; Data directives, includes, banks and a phase, with cpu none.
        .cpu    none
        .include "data.inc"

        .org    0x8030
START:  .db     XREG, 'A', "COUNT\0"
.loop:  .dw     START.loop, $
TEXT:   .db     "HELLO"
TEXT_LEN = $ - TEXT
        .assert TEXT_LEN == 5, "five letters"
        .ds     6, 0xEE

        .org    0x8050
        .phase  0x7B00          ; copied to RAM before it runs
RUN:    .db     lo(RUN), hi(RUN)
        .dephase
B3RDSK = 0x4008 @ 3
        .db     bank(B3RDSK)

        .bank   ROM, size=0x10, base=0x4000, number=8, fill=0
R1:     .db     bank(R1), lo(R1), hi(R1)
