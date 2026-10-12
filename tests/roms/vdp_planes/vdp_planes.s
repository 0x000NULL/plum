; vdp_planes.md (MIT): the planes, scrolling and the window, for a screen golden (MacDonald's VDP
; document, "Scrolling", "Window"). Plane B is a checkerboard with line H-scroll in a triangle
; wave (16 pixels deep, 32 lines long); plane A's text sits on 2-cell V-scroll, each 16-pixel
; column 1 pixel lower than the one to its left; the window covers rows 24 and below, unscrolled.

TEST_NAME	macro
	dc.b	"VDP PLANES"
	endm

	include	"../common/plum.inc"

Main:
	lea	VDP_CTRL,a5
	lea	VDP_DATA,a6
	bsr	SolidTiles
	; colours 2 and 3 of palette 0: the checkerboard (Shade-like grey, Cream-like)
	move.l	#$C0040000,(a5)
	move.l	#$0AAA0CCE,(a6)

	; plane B: 64x32 cells of the checkerboard
	move.w	#PLANE_B,d4
	bsr	SetVramWrite
	moveq	#0,d2			; y
.rowb:	moveq	#0,d3			; x
.cellb:	move.w	d2,d0
	eor.w	d3,d0
	andi.w	#1,d0
	addi.w	#$72,d0			; tile 72h or 73h: colour 2 or 3
	move.w	d0,(a6)
	addq.w	#1,d3
	cmpi.w	#64,d3
	bne.s	.cellb
	addq.w	#1,d2
	cmpi.w	#32,d2
	bne.s	.rowb

	; line H-scroll: plane A 0, plane B a triangle wave
	move.w	#$8B07,(a5)		; 2-cell V-scroll, line H-scroll
	move.w	#HSCROLL,d4
	bsr	SetVramWrite
	moveq	#0,d2			; line
.hs:	move.w	#0,(a6)			; plane A
	move.w	d2,d0
	andi.w	#31,d0
	cmpi.w	#16,d0
	blo.s	.up
	moveq	#31,d1
	sub.w	d0,d1
	move.w	d1,d0
.up:	move.w	d0,(a6)			; plane B
	addq.w	#1,d2
	cmpi.w	#240,d2
	bne.s	.hs

	; 2-cell V-scroll: plane A's column n scrolled up by -n (moved down n pixels), plane B 0
	move.l	#$40000010,(a5)
	moveq	#0,d2
.vs:	move.w	d2,d0
	neg.w	d0
	andi.w	#$3FF,d0
	move.w	d0,(a6)			; plane A
	move.w	#0,(a6)			; plane B
	addq.w	#1,d2
	cmpi.w	#20,d2
	bne.s	.vs

	; plane A's text
	moveq	#0,d5
	lea	.t1(pc),a0
	move.w	#PLANE_A+(4*64+2)*2,d4
	bsr	PrintAt
	lea	.t2(pc),a0
	move.w	#PLANE_A+(6*64+2)*2,d4
	bsr	PrintAt
	lea	.t3(pc),a0
	move.w	#PLANE_A+(8*64+2)*2,d4
	bsr	PrintAt

	; the window: rows 24 and below, a band of colour 1 with text in palette 1
	move.w	#$9298,(a5)		; DOWN, from cell row 24
	move.w	#WINDOW+24*64*2,d4
	bsr	SetVramWrite
	move.w	#4*64-1,d1
.wfill:	move.w	#$71,(a6)		; solid colour 1 (Ink)
	dbra	d1,.wfill
	move.l	#$C0420000,(a5)		; palette 2 colour 1: Paper, for the window's text
	move.w	#$0CEE,(a6)
	move.w	#$4000,d5
	lea	.t4(pc),a0
	move.w	#WINDOW+(25*64+2)*2,d4
	bsr	PrintAt

	; checks, from text row 18: the H-scroll table and VSRAM read back as written
	move.w	#18,RES_ROW
	move.l	#$1C0E0003,(a5)		; VRAM read $DC0E: line 3's plane B entry
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	3,"H-SCROLL TABLE LINE 3"
	move.l	#$00080010,(a5)		; VSRAM read entry 4 (column 2, plane A)
	moveq	#0,d0
	move.w	(a6),d0
	andi.w	#$3FF,d0
	CHECK	$3FE,"VSRAM COLUMN 2"
	rts

.t1:	dc.b	"PLANE A: 2-CELL V-SCROLL",0
.t2:	dc.b	"PLANE B: LINE H-SCROLL",0
.t3:	dc.b	"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",0
.t4:	dc.b	"WINDOW: ROWS 24-27, NOT SCROLLED",0
	even

	include	"../common/end.inc"
