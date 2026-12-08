; cuasm disasm --cpu lh5801 --org 0xC000 --names disasm-lh5801-names.inc --data 0xC016-0xC01F disasm-lh5801.bin
; Image: disasm-lh5801.bin  (34 bytes at C000), MD5 c6c3dc1b35a74cdb5c6c64a0024aebe7
	.cpu lh5801
EXTERN           = 0x7A07
MID              = 0xC007   ; inside the instruction at C005
	.org 0xC000
START:
	lda (EXTERN)                    ; C000  a57a07
	ldi a, 0x41                     ; C003  b541
	sta #(0xF00A)                   ; C005  fdaef00a
LOOP:
	dec a                           ; C009  df
	bzr LOOP                        ; C00A  9903
	vej 0xC0                        ; C00C  c0
	sjp SUB                         ; C00D  bec013
	.db 0x9F, 0x00                  ; C010  9f00         bvs 0xC012
	rtn                             ; C012  9a
SUB:
	ldi s, 0x784F                   ; C013  aa784f
TABLE:
	.db 0x01, 0x02, 0x03, 0x04, 0x05, 0x06 ; C016  010203040506
TAB2:
	.db 0x07, 0x08, 0x09, 0x0A      ; C01C  0708090a
	.db 0xBA, 0xC0                  ; C020  bac0
