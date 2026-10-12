; hello.md (MIT): Plum's "hello world", and the app golden the iOS and Android CIs bundle.
;
; Paper background, "HELLO, WORLD" in Ink at 2x on plane A, the plum sprite at 2x above it.
; Uses no DMA: VRAM, CRAM and VSRAM are written through the data port.
;
; For the harness, at $FF0000: 'PLUM' once the main loop is reached, then the main loop's
; bounds ($FF000C, $FF0010), a main-loop pass counter ($FF0004) and a V-int counter ($FF0008).
;
; Build: scripts/build-test-roms.ps1 (vasm, pinned in scripts/rom-toolchain-pin.txt).

RAM_MAGIC	equ	$FF0000
RAM_LOOPS	equ	$FF0004
RAM_VINTS	equ	$FF0008
RAM_MAIN	equ	$FF000C
RAM_MAIN_END	equ	$FF0010

VDP_DATA	equ	$C00000
VDP_CTRL	equ	$C00004

PLANE_A		equ	$C000
SPRITES		equ	$D800
PLUM_TILE	equ	33		; after the blank tile and 8 glyphs of 4 tiles
TEXT_ROW	equ	14
TEXT_COL	equ	8		; (40 - 2 * 12) / 2

	org	0

; ---- vectors ----
	dc.l	$00FFFE00		; SSP
	dc.l	Start			; PC
	rept	28
	dc.l	ErrorTrap			; 2-29
	endr
	dc.l	VInt			; 30: level 6
	rept	33
	dc.l	ErrorTrap			; 31-63
	endr

; ---- header ($100) ----
	dc.b	"SEGA MEGA DRIVE "
	dc.b	"(C)PLUM 2026.OCT"
.dom:	dc.b	"PLUM HELLO, WORLD"
	dcb.b	48-(*-.dom),' '
.ovs:	dc.b	"PLUM HELLO, WORLD"
	dcb.b	48-(*-.ovs),' '
	dc.b	"GM 00000000-00"
	dc.w	0			; checksum (patched by the build)
.io:	dc.b	"J"
	dcb.b	16-(*-.io),' '
	dc.l	0, RomEnd-1		; ROM
	dc.l	$FF0000, $FFFFFF	; RAM
	dcb.b	12,' '			; no backup RAM
	dcb.b	12,' '			; modem
	dcb.b	40,' '			; memo
.reg:	dc.b	"JUE"
	dcb.b	16-(*-.reg),' '

; ---- code ($200) ----
Start:
	move.w	#$2700,sr
	; TMSS: write 'SEGA' if the console has it
	move.b	$A10001,d0
	andi.b	#$0F,d0
	beq.s	.notmss
	move.l	#'SEGA',$A14000
.notmss:
	lea	VDP_DATA,a5
	lea	VDP_CTRL,a6
	tst.w	(a6)			; clears a half-written command

	; registers
	lea	VdpRegs(pc),a0
	moveq	#(VdpRegsEnd-VdpRegs)/2-1,d1
.regs:	move.w	(a0)+,(a6)
	dbra	d1,.regs

	; clear VRAM (64 KB)
	move.l	#$40000000,(a6)
	moveq	#0,d0
	move.w	#$4000-1,d1
.vram:	move.l	d0,(a5)
	dbra	d1,.vram

	; clear CRAM, then palettes 0 and 1
	move.l	#$C0000000,(a6)
	moveq	#32-1,d1
.cram:	move.l	d0,(a5)
	dbra	d1,.cram
	move.l	#$C0000000,(a6)
	move.l	Palette0(pc),(a5)
	move.l	#$C0200000,(a6)
	lea	Palette1(pc),a0
	moveq	#5-1,d1
.pal1:	move.w	(a0)+,(a5)
	dbra	d1,.pal1

	; clear VSRAM
	move.l	#$40000010,(a6)
	moveq	#20-1,d1
.vsram:	move.l	d0,(a5)
	dbra	d1,.vsram

	; tiles from tile 1: the glyphs, then the plum
	move.l	#$40200000,(a6)
	lea	GlyphTiles(pc),a0
	move.w	#(PlumTilesEnd-GlyphTiles)/4-1,d1
.tiles:	move.l	(a0)+,(a5)
	dbra	d1,.tiles

	; the text, each glyph 2x2 cells
	lea	HelloText(pc),a1
	moveq	#TEXT_COL,d2
.char:	moveq	#0,d0
	move.b	(a1)+,d0
	beq.s	.textdone
	cmpi.b	#' ',d0
	beq.s	.next
	lea	Glyphs(pc),a2
	moveq	#0,d3
.find:	cmp.b	(a2)+,d0
	beq.s	.found
	addq.w	#1,d3
	bra.s	.find
.found:	lsl.w	#2,d3
	addq.w	#1,d3			; the glyph's first tile
	move.w	#TEXT_ROW*64,d4
	add.w	d2,d4
	add.w	d4,d4
	addi.w	#PLANE_A,d4
	bsr.s	SetVramWrite
	move.w	d3,(a5)
	addq.w	#1,d3
	move.w	d3,(a5)
	addq.w	#1,d3
	addi.w	#64*2,d4		; the row below
	bsr.s	SetVramWrite
	move.w	d3,(a5)
	addq.w	#1,d3
	move.w	d3,(a5)
.next:	addq.w	#2,d2
	bra.s	.char
.textdone:

	; the plum: one 32x32 sprite, palette 1
	move.w	#SPRITES,d4
	bsr.s	SetVramWrite
	move.w	#128+64,(a5)		; y
	move.w	#$0F00,(a5)		; 4x4 cells, the last sprite
	move.w	#$2000+PLUM_TILE,(a5)	; palette 1
	move.w	#128+144,(a5)		; x

	move.l	#MainLoop,RAM_MAIN
	move.l	#MainLoopEnd,RAM_MAIN_END
	move.l	#'PLUM',RAM_MAGIC
	move.w	#$8174,(a6)		; display on, V-int on
	move.w	#$2000,sr

MainLoop:
	addq.l	#1,RAM_LOOPS
	move.l	RAM_VINTS,d0
.wait:	cmp.l	RAM_VINTS,d0		; until the next V-int
	beq.s	.wait
	bra.s	MainLoop
MainLoopEnd:

; d4.w = a VRAM address: sets up a VRAM write there. Uses d5-d6.
SetVramWrite:
	moveq	#0,d5
	move.w	d4,d5
	move.l	d5,d6
	andi.w	#$3FFF,d5
	swap	d5
	lsr.w	#7,d6
	lsr.w	#7,d6
	or.w	d6,d5
	ori.l	#$40000000,d5
	move.l	d5,(a6)
	rts

VInt:
	addq.l	#1,RAM_VINTS
	rte

ErrorTrap:
	bra.s	ErrorTrap

VdpRegs:
	dc.w	$8004			; mode 1: no H-int
	dc.w	$8134			; mode 2: display off, V-int on, DMA on, mode 5
	dc.w	$8200+(PLANE_A>>10)	; plane A
	dc.w	$832C			; window $B000
	dc.w	$8407			; plane B $E000
	dc.w	$8500+(SPRITES>>9)	; sprites
	dc.w	$8600
	dc.w	$8700			; backdrop: palette 0 colour 0
	dc.w	$8800
	dc.w	$8900
	dc.w	$8AFF			; H-int counter
	dc.w	$8B00			; full-screen scrolling
	dc.w	$8C81			; H40, no interlace, no shadow/highlight
	dc.w	$8D37			; H-scroll $DC00
	dc.w	$8E00
	dc.w	$8F02			; auto-increment 2
	dc.w	$9001			; planes 64x32 cells
	dc.w	$9100			; no window
	dc.w	$9200
VdpRegsEnd:

HelloText:	dc.b	"HELLO, WORLD",0
	even

	include	"tiles.inc"

	even
RomEnd:
