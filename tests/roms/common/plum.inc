; plum.inc (MIT): the shared frame of Plum's test ROMs.
;
; A test ROM sets TEST_NAME (a string, at most 40 characters) and defines Main, then includes this
; file first:
;
;	TEST_NAME	macro
;		dc.b	"VDP PORTS"
;		endm
;		include	"../common/plum.inc"
;	Main:	...			; sr = $2700, the VDP set up, the display on
;		rts
;		include	"../common/end.inc"
;
; Main runs its checks with the CHECK macro (d0 against an expected value), which prints
; "OK" or "FAIL" lines on plane A, and returns; the frame then writes the summary and 'DONE'.
;
; The result block the harness reads (plum-test/tests/own_roms.rs), at $FF0000:
;   +$00 'PLUM'   once initialised          +$04 checks passed (word)  +$06 failed (word)
;   +$08 'DONE'   once Main returned        +$0C first failing check (word, 1-based; 0 = none)
;   +$0E checks run (word)                  +$10 V-ints (long)         +$1C H-ints (long)
;   +$14 the H-int handler (long)           +$18 the V-int handler (long)
;   +$20 the text row (word)                +$22 an exception's vector number (word)
;   +$100 onwards: the test's own.

RES_MAGIC	equ	$FF0000
RES_PASS	equ	$FF0004
RES_FAIL	equ	$FF0006
RES_DONE	equ	$FF0008
RES_FIRST	equ	$FF000C
RES_CHECKS	equ	$FF000E
RES_VINTS	equ	$FF0010
RES_HINT_VEC	equ	$FF0014
RES_VINT_VEC	equ	$FF0018
RES_HINTS	equ	$FF001C
RES_ROW		equ	$FF0020
RES_EXC		equ	$FF0022
TEST_RAM	equ	$FF0100

VDP_DATA	equ	$C00000
VDP_CTRL	equ	$C00004
VDP_HV		equ	$C00008

PLANE_A		equ	$C000
WINDOW		equ	$B000
PLANE_B		equ	$E000
SPRITES		equ	$D800
HSCROLL		equ	$DC00

; the VDP's control word for a VRAM/CRAM/VSRAM write or read at address \1
VRAM_W		macro
	dc.l	($40000000|((\1)&$3FFF)<<16|((\1)>>14))
	endm

; CHECK expected, "name": compares d0.l with expected, counts it, prints it. Keeps d2-d7/a1-a6.
CHECK		macro
	move.l	#\1,d1
	lea	.n\@(pc),a0
	bsr	_Check
	bra.s	.e\@
.n\@:	dc.b	\2,0
	even
.e\@:
	endm

; PRINT "text": prints a line (no check).
PRINT		macro
	lea	.p\@(pc),a0
	bsr	_PrintLine
	bra.s	.e\@
.p\@:	dc.b	\1,0
	even
.e\@:
	endm

	org	0

; ---- vectors ----
	dc.l	$00FFFE00, _Start
	rept	26
	dc.l	_Exception		; 2-27
	endr
	dc.l	_HInt			; 28: level 4
	dc.l	_Exception		; 29
	dc.l	_VInt			; 30: level 6
	rept	33
	dc.l	_Exception		; 31-63
	endr

; ---- header ($100) ----
	dc.b	"SEGA MEGA DRIVE "
	dc.b	"(C)PLUM 2026.OCT"
.dom:	TEST_NAME
	dcb.b	48-(*-.dom),' '
.ovs:	TEST_NAME
	dcb.b	48-(*-.ovs),' '
	dc.b	"GM 00000000-00"
	dc.w	0			; checksum (patched by the build)
.io:	dc.b	"J"
	dcb.b	16-(*-.io),' '
	dc.l	0, _RomEnd-1
	dc.l	$FF0000, $FFFFFF
	dcb.b	12,' '
	dcb.b	12,' '
	dcb.b	40,' '
.reg:	dc.b	"JUE"
	dcb.b	16-(*-.reg),' '

; ---- the frame ----
_Start:
	move.w	#$2700,sr
	move.b	$A10001,d0
	andi.b	#$0F,d0
	beq.s	.notmss
	move.l	#'SEGA',$A14000
.notmss:
	; clear the result block and the test's RAM
	lea	RES_MAGIC,a0
	move.w	#$400/4-1,d1
.ram:	clr.l	(a0)+
	dbra	d1,.ram
	move.l	#_Rts,RES_HINT_VEC
	move.l	#_Rts,RES_VINT_VEC
	move.w	#1,RES_ROW
	bsr	ResetVdp
	move.l	#'PLUM',RES_MAGIC
	lea	.title(pc),a0
	bsr	_PrintLine
	addq.w	#1,RES_ROW
	move.w	#$8174,VDP_CTRL		; display and V-int on
	bsr	Main
	move.w	#$2700,sr
	; the summary: "N/M PASSED", or "SCREEN ONLY" for a ROM with no checks
	addq.w	#1,RES_ROW
	tst.w	RES_CHECKS
	bne.s	.counts
	lea	.screen(pc),a0
	moveq	#0,d5
	bsr	_PrintLineAttr
	bra.s	.done
.counts:
	moveq	#0,d0
	move.w	RES_PASS,d0
	lea	TEST_RAM-$20,a1		; a scratch line buffer below the test's RAM
	bsr	_Dec
	move.b	#'/',(a1)+
	move.w	RES_CHECKS,d0
	bsr	_Dec
	lea	.passed(pc),a0
.cat:	move.b	(a0)+,(a1)+
	bne.s	.cat
	lea	TEST_RAM-$20,a0
	moveq	#0,d5
	tst.w	RES_FAIL
	beq.s	.allok
	move.w	#$2000,d5		; red when anything failed
.allok:	bsr	_PrintLineAttr
.done:	move.l	#'DONE',RES_DONE
	move.w	#$2000,sr
.idle:	bra.s	.idle
.title:	TEST_NAME
	dc.b	0
.passed:	dc.b	" PASSED",0
.screen:	dc.b	"SCREEN ONLY",0
	even

_HInt:
	addq.l	#1,RES_HINTS
	movem.l	d0-d1/a0-a1,-(sp)
	movea.l	RES_HINT_VEC,a0
	jsr	(a0)
	movem.l	(sp)+,d0-d1/a0-a1
	rte

_VInt:
	addq.l	#1,RES_VINTS
	movem.l	d0-d1/a0-a1,-(sp)
	movea.l	RES_VINT_VEC,a0
	jsr	(a0)
	movem.l	(sp)+,d0-d1/a0-a1
	rte

_Rts:	rts

_Exception:
	move.w	#$2700,sr
	move.w	#$FFFF,RES_EXC
	move.l	#'EXC!',RES_DONE
.stop:	bra.s	.stop

; ResetVdp: the registers below, VRAM/CRAM/VSRAM cleared, the font at tiles 20h-5Fh, palette 0
; (Paper, Ink) and palette 1 (Paper, Seed). Display off.
ResetVdp:
	lea	VDP_CTRL,a0
	tst.w	(a0)
	lea	_VdpRegs(pc),a1
	moveq	#(_VdpRegsEnd-_VdpRegs)/2-1,d1
.regs:	move.w	(a1)+,(a0)
	dbra	d1,.regs
	moveq	#0,d0
	move.l	#$40000000,(a0)
	move.w	#$4000-1,d1
.vram:	move.l	d0,VDP_DATA
	dbra	d1,.vram
	move.l	#$C0000000,(a0)
	moveq	#32-1,d1
.cram:	move.l	d0,VDP_DATA
	dbra	d1,.cram
	move.l	#$40000010,(a0)
	moveq	#20-1,d1
.vsram:	move.l	d0,VDP_DATA
	dbra	d1,.vsram
	move.l	#$C0000000,(a0)
	move.l	#$0CEE0222,VDP_DATA	; palette 0: Paper, Ink
	move.l	#$C0200000,(a0)
	move.l	#$0CEE022C,VDP_DATA	; palette 1: Paper, Seed
	move.l	#$44000000,(a0)		; tile 20h
	lea	FontTiles(pc),a1
	move.w	#(FontTilesEnd-FontTiles)/4-1,d1
.font:	move.l	(a1)+,VDP_DATA
	dbra	d1,.font
	rts

_VdpRegs:
	dc.w	$8004			; mode 1: no H-int
	dc.w	$8134			; mode 2: display off, V-int on, DMA on, mode 5
	dc.w	$8200+(PLANE_A>>10)
	dc.w	$8300+(WINDOW>>10)
	dc.w	$8400+(PLANE_B>>13)
	dc.w	$8500+(SPRITES>>9)
	dc.w	$8600
	dc.w	$8700			; backdrop: palette 0 colour 0
	dc.w	$8800
	dc.w	$8900
	dc.w	$8AFF
	dc.w	$8B00			; full-screen scrolling
	dc.w	$8C81			; H40
	dc.w	$8D00+(HSCROLL>>10)
	dc.w	$8E00
	dc.w	$8F02
	dc.w	$9001			; 64x32 cells
	dc.w	$9100
	dc.w	$9200
_VdpRegsEnd:

; SetVramWrite: d4.w = a VRAM address; sets up a write there. Uses d4.
SetVramWrite:
	andi.l	#$FFFF,d4
	lsl.l	#2,d4
	lsr.w	#2,d4
	swap	d4
	ori.l	#$40000000,d4
	move.l	d4,VDP_CTRL
	rts

; _PrintLine: prints the string at a0 on the next text row (column 1), in palette 0.
_PrintLine:
	moveq	#0,d5
; _PrintLineAttr: the same with d5.w added to each name-table entry (palette, priority).
_PrintLineAttr:
	movem.l	d0-d1/d4,-(sp)
	move.w	RES_ROW,d4
	cmpi.w	#27,d4
	bls.s	.row
	move.w	#27,d4			; past the bottom: overwrite the last row
.row:	lsl.w	#7,d4			; 64 cells * 2 bytes
	addi.w	#PLANE_A+2,d4
	bsr.s	SetVramWrite
	moveq	#38-1,d1
.char:	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.pad
	add.w	d5,d0
	move.w	d0,VDP_DATA
	dbra	d1,.char
	bra.s	.done
.pad:	move.w	#0,VDP_DATA
	dbra	d1,.pad
.done:	addq.w	#1,RES_ROW
	movem.l	(sp)+,d0-d1/d4
	rts

; _Check: d0 = got, d1 = expected, a0 = the check's name.
_Check:
	movem.l	d2-d7/a1-a6,-(sp)
	addq.w	#1,RES_CHECKS
	lea	TEST_RAM-$40,a1		; the line buffer
	cmp.l	d1,d0
	bne.s	.fail
	addq.w	#1,RES_PASS
	move.b	#'O',(a1)+
	move.b	#'K',(a1)+
	move.b	#' ',(a1)+
.name:	move.b	(a0)+,(a1)+
	bne.s	.name
	lea	TEST_RAM-$40,a0
	bsr	_PrintLine
	movem.l	(sp)+,d2-d7/a1-a6
	rts
.fail:	addq.w	#1,RES_FAIL
	tst.w	RES_FIRST
	bne.s	.notfirst
	move.w	RES_CHECKS,RES_FIRST
.notfirst:
	move.l	d0,d2
	move.b	#'X',(a1)+
	move.b	#' ',(a1)+
.fname:	move.b	(a0)+,(a1)+
	bne.s	.fname
	subq.l	#1,a1
	move.b	#' ',(a1)+
	move.l	d2,d0
	bsr.s	_Hex
	clr.b	(a1)
	lea	TEST_RAM-$40,a0
	move.w	#$2000,d5		; palette 1 (Seed)
	bsr	_PrintLineAttr
	movem.l	(sp)+,d2-d7/a1-a6
	rts

; _Hex: d0.l as 8 hex digits at a1 (advanced). Uses d1-d2.
_Hex:
	moveq	#8-1,d2
.digit:	rol.l	#4,d0
	move.b	d0,d1
	andi.b	#$0F,d1
	addi.b	#'0',d1
	cmpi.b	#'9',d1
	bls.s	.put
	addq.b	#'A'-'9'-1,d1
.put:	move.b	d1,(a1)+
	dbra	d2,.digit
	rts

; _Dec: d0.w (unsigned) in decimal at a1 (advanced). Uses d1-d3.
_Dec:
	andi.l	#$FFFF,d0
	moveq	#0,d3			; digits pushed
.div:	divu	#10,d0
	swap	d0
	move.w	d0,-(sp)
	clr.w	d0
	swap	d0
	addq.w	#1,d3
	tst.w	d0
	bne.s	.div
	subq.w	#1,d3
.pop:	move.w	(sp)+,d1
	addi.b	#'0',d1
	move.b	d1,(a1)+
	dbra	d3,.pop
	clr.b	(a1)
	rts

; SolidTiles: tiles 70h-7Fh, each filled with colour 0-15. Uses d0-d1.
SolidTiles:
	move.l	#$4E000000,VDP_CTRL	; tile 70h (VRAM $0E00)
	moveq	#0,d0
.tile:	moveq	#8-1,d1
.row:	move.l	d0,VDP_DATA
	dbra	d1,.row
	addi.l	#$11111111,d0
	bcc.s	.tile			; 16 tiles: d0 wraps past $FFFFFFFF after colour 15
	rts

; PrintAt: the string at a0 in the name table cell at VRAM address d4.w, each entry + d5.w.
; Uses d0, d4.
PrintAt:
	bsr	SetVramWrite
.char:	moveq	#0,d0
	move.b	(a0)+,d0
	beq.s	.done
	add.w	d5,d0
	move.w	d0,VDP_DATA
	bra.s	.char
.done:	rts

; WaitVint: waits for the next V-int (interrupts must be on). Uses d0.
WaitVint:
	move.l	RES_VINTS,d0
.wait:	cmp.l	RES_VINTS,d0
	beq.s	.wait
	rts

	include	"../common/font.inc"
