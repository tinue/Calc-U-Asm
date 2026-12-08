; cuasm disasm --cpu z80u --org 0x4000 --names disasm-z80u-names.inc --data 0x401A-0x4026 disasm-z80u.bin
; Image: disasm-z80u.bin  (42 bytes at 4000), MD5 b46a7761da2acece3e55d09e8e6fea1e
	.cpu z80u
MID              = 0x4007   ; inside the instruction at 4005
EXTERN           = 0x7A07
	.org 0x4000
START:
	ld a, 0x12                      ; 4000  3e12
LOOP:
	ld hl, EXTERN                   ; 4002  21077a
	ld (ix + 0x05), 0x40            ; 4005  dd360540
	ld a, ixh                       ; 4009  dd7c
	sll b                           ; 400B  cb30
	jr nz, LOOP                     ; 400D  20f3
	call SUB                        ; 400F  cd1940
	.db 0xED, 0x4C                  ; 4012  ed4c         neg
	.db 0xDD                        ; 4014  dd           nop
	nop                             ; 4015  00
	jp START                        ; 4016  c30040
SUB:
	ret                             ; 4019  c9
TABLE:
	.db 0x48, 0x45, 0x4C, 0x4C, 0x4F, 0x00, 0x01, 0x02 ; 401A  48454c4c4f000102
	.db 0x03                        ; 4022  03
TAB2:
	.db 0x04, 0x05, 0x06, 0x07      ; 4023  04050607
	rst 0x38                        ; 4027  ff
	.db 0xC3, 0x00                  ; 4028  c300
