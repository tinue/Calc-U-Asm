; cuasm disasm --cpu sc61860 --org 0x8000 --names disasm-sc61860-names.inc --data 0x8011-0x801A disasm-sc61860.bin
; Image: disasm-sc61860.bin  (29 bytes at 8000), MD5 1868ee7b8a016e9756560bf5214032e4
	.cpu sc61860
EXTERN           = 0x7A07
MID              = 0x8004   ; inside the instruction at 8003
	.org 0x8000
START:
	lp 0x20                         ; 8000  a0
	lii 0x05                        ; 8001  0005
	lidp EXTERN                     ; 8003  107a07
LOOP:
	deci                            ; 8006  41
	jrnzm LOOP                      ; 8007  2902
	cal 0x0123                      ; 8009  e123
	call SUB                        ; 800B  788010
	nopw                            ; 800E  4d
	rtn                             ; 800F  37
SUB:
	rtn                             ; 8010  37
TABLE:
	.db 0x01, 0x02, 0x03, 0x04, 0x05, 0x06 ; 8011  010203040506
TAB2:
	.db 0x07, 0x08, 0x09, 0x0A      ; 8017  0708090a
	.db 0x79, 0x80                  ; 801B  7980
