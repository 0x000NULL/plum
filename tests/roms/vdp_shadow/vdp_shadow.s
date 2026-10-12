; vdp_shadow.md (MIT): shadow/highlight, for a screen golden (MacDonald's VDP document,
; "Shadow/highlight"). Plane B is eight low-priority colour bars across the screen (cell rows
; 2-20), so with the mode on they are shadowed. Bands, top to bottom:
;   1. y 24-55: plane A repeats the bars in high-priority cells (normal); a high-priority
;      highlight operator sprite (palette 3 colour 14) at x 200 brightens them, a shadow
;      operator (colour 15) at x 248 darkens them (high priority so the sprite is on top)
;   2. y 72-103: the shadowed bars; a highlight operator at x 40 lifts them to normal, a shadow
;      operator at x 120 leaves them shadowed
;   3. y 120-151: sprites of a plain colour: low priority at x 40 (shadowed), high priority at
;      x 120 (normal), and palette 0 colour 14 at low priority at x 200 (always normal)
; Nothing here can be read back, so there are no checks: the screen golden is the test.

TEST_NAME	macro
	dc.b	"VDP SHADOW"
	endm

	include	"../common/plum.inc"

SAT		equ	TEST_RAM		; the sprite table, built here and copied to VRAM
SPR_COUNT	equ	TEST_RAM+$280		; sprites added (word)

T_HILITE	equ	$100			; 16 solid tiles each: colour 14, colour 15, colour 2
T_SHADOW	equ	$110
T_PLAIN		equ	$120

; SPRITE y, size, tile word, x (screen coordinates): appends a sprite to the table
SPRITE		macro
	move.w	#(\1)+128,d0
	move.w	#(\2),d1
	move.w	#(\3),d2
	move.w	#(\4)+128,d3
	bsr	AddSprite
	endm

Main:
	lea	VDP_CTRL,a5
	lea	VDP_DATA,a6
	bsr	SolidTiles
	; palette 0 colours 2-9: the bars; colour 14: the always-normal sprite colour
	move.l	#$C0040000,(a5)
	lea	BarColours(pc),a0
	moveq	#8-1,d1
.pal:	move.w	(a0)+,(a6)
	dbra	d1,.pal
	move.l	#$C01C0000,(a5)
	move.w	#$0E0E,(a6)
	; palette 3 colour 2: the plain sprites
	move.l	#$C0640000,(a5)
	move.w	#$00EE,(a6)

	; 4x4-cell sprites take 16 consecutive tiles, so each solid colour gets a block of 16
	move.w	#T_HILITE*32,d4
	move.l	#$EEEEEEEE,d0
	bsr	SolidBlock
	move.w	#T_SHADOW*32,d4
	move.l	#$FFFFFFFF,d0
	bsr	SolidBlock
	move.w	#T_PLAIN*32,d4
	move.l	#$22222222,d0
	bsr	SolidBlock

	; plane B: the bars, 5 cells wide, low priority, on cell rows 2-20 (the title and the summary
	; stay on the backdrop)
	move.w	#PLANE_B+2*64*2,d4
	bsr	SetVramWrite
	moveq	#19-1,d2
.rowb:	moveq	#0,d3
.cellb:	bsr	BarTile
	move.w	d0,(a6)
	addq.w	#1,d3
	cmpi.w	#64,d3
	bne.s	.cellb
	dbra	d2,.rowb

	; plane A: the same bars in high-priority cells, rows 3-6
	move.w	#PLANE_A+3*64*2,d4
	bsr	SetVramWrite
	moveq	#4-1,d2
.rowa:	moveq	#0,d3
.cella:	bsr	BarTile
	ori.w	#$8000,d0
	move.w	d0,(a6)
	addq.w	#1,d3
	cmpi.w	#64,d3
	bne.s	.cella
	dbra	d2,.rowa

	; the sprites
	clr.w	SPR_COUNT
	SPRITE	24,$0F00,$E000+T_HILITE,200
	SPRITE	24,$0F00,$E000+T_SHADOW,248
	SPRITE	72,$0F00,$6000+T_HILITE,40
	SPRITE	72,$0F00,$6000+T_SHADOW,120
	SPRITE	120,$0F00,$6000+T_PLAIN,40
	SPRITE	120,$0F00,$E000+T_PLAIN,120
	SPRITE	120,$0F00,$0000+T_HILITE,200	; colour 14 of palette 0, not an operator
	move.w	#SPRITES,d4
	bsr	SetVramWrite
	lea	SAT,a0
	move.w	SPR_COUNT,d1
	lsl.w	#2,d1
	subq.w	#1,d1
.copy:	move.w	(a0)+,(a6)
	dbra	d1,.copy

	; shadow/highlight on (register 12: H40 and bit 3)
	move.w	#$8C89,(a5)
	move.w	#22,RES_ROW
	rts

; BarTile: d3 the cell column; d0 the bar's solid tile (72h-79h, colours 2-9).
BarTile:
	moveq	#0,d0
	move.w	d3,d0
	divu	#5,d0
	andi.w	#7,d0
	addi.w	#$72,d0
	rts

; SolidBlock: d4 the VRAM address, d0 a row of the colour; writes 16 solid tiles.
SolidBlock:
	bsr	SetVramWrite
	move.w	#16*8-1,d1
.row:	move.l	d0,(a6)
	dbra	d1,.row
	rts

; AddSprite: d0 y, d1 size (in the high byte), d2 tile word, d3 x (all with the 128 offset).
; Each sprite links to the next; the newest ends the list.
AddSprite:
	lea	SAT,a0
	move.w	SPR_COUNT,d4
	move.w	d4,d5
	lsl.w	#3,d5
	adda.w	d5,a0
	move.w	d0,(a0)+
	move.w	d1,(a0)+		; link 0 for now
	move.w	d2,(a0)+
	move.w	d3,(a0)+
	tst.w	d4
	beq.s	.first
	or.w	d4,-14(a0)		; the previous sprite links here
.first:	addq.w	#1,SPR_COUNT
	rts

BarColours:
	dc.w	$000E,$006E,$00EE,$00E0,$0EE0,$0E00,$0E08,$0888

	include	"../common/end.inc"
