; Each line below is wrong in a different way.
        .cpu    none
        ORG     $4000
        .org    0x4000
X       EQU     3
        .db     300, NOPE
        .db     >0x1234
A = 1
A = 2
        .org    LATER
LATER = 0x10
        .assert A == 1
        .db     'AB'
