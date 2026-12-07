; Diagnostics in macro expansions point at the call, with a note per level (syntax §8, §11).
        .cpu    sc61860
        .macro  byte    v
        .db     v
        .endm
        .macro  twice   v
        byte    v
        byte    v + 1
        .endm
        .macro  farcall target
        .assert hasbank(target), "farcall needs a constant with a bank: use call"
        call    target
        .endm
        .macro  recurse
        recurse
        .endm

        .org    0x8030
        byte    300
        twice   255
MYSUB   = 0x4008
        farcall MYSUB
        twice
        recurse
