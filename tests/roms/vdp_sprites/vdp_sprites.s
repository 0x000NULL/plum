; vdp_sprites.md (MIT): sprites, for a screen golden and self-checks (MacDonald's VDP document,
; "Sprites"). Rows, top to bottom:
;   1. sizes: 1x1 to 4x4 cells (8 to 32 pixels); a sprite's cells take consecutive tiles down
;      each column, so from the solid tiles they come out as a run of colours
;   2. flips: an "F" glyph sprite plain, H-flipped, V-flipped, both
;   3. the per-line limit: 21 8x8 sprites on one line in H40; the 21st is not drawn
;   4. masking: a sprite at x = 0 after a visible one hides the rest of that line's sprites
;      (the 2x2 one's lower half is below the mask and shows)
;   5. priority: low and high priority sprites under and over high-priority plane A cells;
;      the two high ones overlap, and the earlier one in the list is on top
; The status register's overflow and collision flags are checked too.

TEST_NAME	macro
	dc.b	"VDP SPRITES"
	endm

	include	"../common/plum.inc"

SAT		equ	TEST_RAM		; the sprite table, built here and copied to VRAM
SPR_COUNT	equ	TEST_RAM+$280		; sprites added (word)
VINT_STATUS	equ	TEST_RAM+$282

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
	; palette 3: a colour per entry for the sprites (1-15)
	move.l	#$C0620000,(a5)
	lea	SpritePalette(pc),a0
	moveq	#15-1,d1
.pal:	move.w	(a0)+,(a6)
	dbra	d1,.pal
	clr.w	SPR_COUNT

	; 1. sizes, at y 24: 1x1, 2x2, 3x3, 4x4, 4x1, 1x4 (solid tiles of colours 2-7)
	SPRITE	24,$0000,$6000+$72,16
	SPRITE	24,$0500,$6000+$73,40
	SPRITE	24,$0A00,$6000+$74,72
	SPRITE	24,$0F00,$6000+$75,112
	SPRITE	24,$0C00,$6000+$76,160
	SPRITE	24,$0300,$6000+$77,200
	; 2. flips, at y 64: the "F" glyph (palette 3 colour 1) as 1x1 sprites
	SPRITE	64,$0000,$6000+'F',16
	SPRITE	64,$0000,$6800+'F',32
	SPRITE	64,$0000,$7000+'F',48
	SPRITE	64,$0000,$7800+'F',64
	; 3. the line limit, at y 88: 21 sprites of 8x8 on one line (the 21st, at x 216, stays hidden)
	moveq	#0,d6
.limit:	move.w	d6,d3
	lsl.w	#3,d3
	add.w	d6,d3
	add.w	d6,d3			; x = 10n + 16
	addi.w	#16+128,d3
	move.w	#88+128,d0
	moveq	#0,d1
	move.w	#$6078,d2		; colour 8
	bsr	AddSprite
	addq.w	#1,d6
	cmpi.w	#21,d6
	bne.s	.limit
	; 4. masking, at y 112: a visible sprite, then one at x = 0, then three more: hidden
	SPRITE	112,$0000,$6079,16
	SPRITE	112,$0000,$6079,-128
	SPRITE	112,$0000,$607A,40
	SPRITE	112,$0000,$607A,56
	SPRITE	112,$0500,$607A,72
	; 5. priority, at y 144: plane A has high-priority cells of colour 1 at x 16-111; a low
	;    sprite hides under them, a high one shows over them; two overlap (collision)
	SPRITE	144,$0500,$607B,24
	SPRITE	144,$0500,$E07C,64
	SPRITE	144,$0500,$E07D,72

	; plane A's high-priority band for row 5
	move.w	#PLANE_A+(18*64+2)*2,d4
	bsr	SetVramWrite
	moveq	#12-1,d1
.band:	move.w	#$8071,(a6)		; high priority, colour 1
	dbra	d1,.band
	move.w	#PLANE_A+(19*64+2)*2,d4
	bsr	SetVramWrite
	moveq	#12-1,d1
.band2:	move.w	#$8071,(a6)
	dbra	d1,.band2

	; copy the table to VRAM
	move.w	#SPRITES,d4
	bsr	SetVramWrite
	lea	SAT,a0
	move.w	SPR_COUNT,d1
	lsl.w	#2,d1
	subq.w	#1,d1
.copy:	move.w	(a0)+,(a6)
	dbra	d1,.copy

	; the flags: read the status at a V-int after a whole frame of sprites
	move.l	#StatusProbe,RES_VINT_VEC
	move.w	#$2000,sr
	bsr	WaitVint
	bsr	WaitVint
	move.l	#_Rts,RES_VINT_VEC
	move.w	#22,RES_ROW		; below the sprite rows
	moveq	#0,d0
	move.w	VINT_STATUS,d0
	andi.w	#$0040,d0
	CHECK	$40,"OVERFLOW FLAG (21 ON A LINE)"
	moveq	#0,d0
	move.w	VINT_STATUS,d0
	andi.w	#$0020,d0
	CHECK	$20,"COLLISION FLAG"
	move.w	VDP_CTRL,d0		; a read clears both
	moveq	#0,d0
	move.w	VDP_CTRL,d0
	andi.w	#$0060,d0
	CHECK	0,"FLAGS CLEAR ON READ"
	rts

StatusProbe:
	move.w	VDP_CTRL,VINT_STATUS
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

SpritePalette:
	dc.w	$0222,$0AAA,$000E,$00E0,$0E00,$00EE,$0E0E,$0EE0
	dc.w	$008E,$0E80,$080E,$0444,$02CE,$0C2E,$0EEE

	include	"../common/end.inc"
