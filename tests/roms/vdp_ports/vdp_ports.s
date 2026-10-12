; vdp_ports.md (MIT): the VDP's ports, self-checking (MacDonald's VDP document, "VDP ports",
; "Accessing VDP RAM", "Status register", "HV counter").

TEST_NAME	macro
	dc.b	"VDP PORTS"
	endm

	include	"../common/plum.inc"

VINT_HV		equ	TEST_RAM		; the HV counter, read in the V-int handler
VINT_STATUS	equ	TEST_RAM+2		; the status register, read there too

Main:
	lea	VDP_CTRL,a5
	lea	VDP_DATA,a6

	; a VRAM word written and read back
	move.l	#$50000000,(a5)		; VRAM write $1000
	move.w	#$1234,(a6)
	move.l	#$10000000,(a5)		; VRAM read $1000
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	$1234,"VRAM WORD READS BACK"

	; an odd address writes the word byte-swapped at the even address
	move.l	#$50030000,(a5)		; VRAM write $1003
	move.w	#$ABCD,(a6)
	move.l	#$10020000,(a5)		; VRAM read $1002
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	$CDAB,"ODD VRAM ADDRESS SWAPS BYTES"

	; auto-increment 4
	move.w	#$8F04,(a5)
	move.l	#$51000000,(a5)		; VRAM write $1100
	move.w	#$1111,(a6)
	move.w	#$2222,(a6)
	move.w	#$8F02,(a5)
	move.l	#$11040000,(a5)		; VRAM read $1104
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	$2222,"AUTO-INCREMENT 4"
	move.l	#$11020000,(a5)		; VRAM read $1102: untouched
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	$0000,"AUTO-INCREMENT SKIPS"

	; reads advance the address too (the increment first: a register write between the command
	; and the read would clear the code register's target bits)
	move.w	#$8F04,(a5)
	move.l	#$11000000,(a5)		; VRAM read $1100
	move.w	(a6),d0
	moveq	#0,d0
	move.w	(a6),d0			; $1104
	move.w	#$8F02,(a5)
	CHECK	$2222,"READS AUTO-INCREMENT"

	; CRAM keeps 9 bits
	move.l	#$C07E0000,(a5)		; CRAM write colour 63
	move.w	#$FFFF,(a6)
	move.l	#$007E0020,(a5)		; CRAM read colour 63
	moveq	#0,d0
	move.w	(a6),d0
	andi.w	#$0EEE,d0		; the other bits read back undefined
	CHECK	$0EEE,"CRAM KEEPS 9 BITS"

	; VSRAM keeps 11 bits
	move.l	#$40060010,(a5)		; VSRAM write entry 3
	move.w	#$FFFF,(a6)
	move.l	#$00060010,(a5)		; VSRAM read entry 3
	moveq	#0,d0
	move.w	(a6),d0
	andi.w	#$07FF,d0
	CHECK	$07FF,"VSRAM KEEPS 11 BITS"
	move.l	#$40060010,(a5)
	move.w	#0,(a6)

	; a status read clears a half-written command: the next word is a register write
	move.w	#$4000,(a5)		; first half of a VRAM write
	move.w	(a5),d0
	move.w	#$8F04,(a5)		; now a register write, not the second half
	move.l	#$52000000,(a5)		; VRAM write $1200
	move.w	#$3333,(a6)
	move.w	#$4444,(a6)
	move.w	#$8F02,(a5)
	move.l	#$12040000,(a5)		; VRAM read $1204
	moveq	#0,d0
	move.w	(a6),d0
	CHECK	$4444,"STATUS READ RESETS THE LATCH"

	; status: FIFO empty, not PAL (NTSC console)
	moveq	#0,d0
	move.w	(a5),d0
	andi.w	#$0201,d0
	CHECK	$0200,"STATUS FIFO EMPTY NTSC"

	; in V-blank at the V-int, not on line 64
	move.l	#VintProbe,RES_VINT_VEC
	move.w	#$2000,sr
	bsr	WaitVint
	bsr	WaitVint
	moveq	#0,d0
	move.w	VINT_STATUS,d0
	andi.w	#$0008,d0
	CHECK	$0008,"V-BLANK AT V-INT"
	moveq	#0,d0
	move.b	VINT_HV,d0
	CHECK	$E0,"V COUNTER AT V-INT IS E0"
.line64:
	cmpi.b	#64,VDP_HV
	bne.s	.line64
	moveq	#0,d0
	move.w	(a5),d0
	andi.w	#$0008,d0
	CHECK	0,"NO V-BLANK ON LINE 64"

	; the V counter counts lines
	move.b	VDP_HV,d2
.next:	cmp.b	VDP_HV,d2
	beq.s	.next
	moveq	#0,d0
	move.b	VDP_HV,d0
	sub.b	d2,d0
	CHECK	1,"V COUNTER STEPS BY 1"

	; 10 frames are 10 V-ints
	move.l	RES_VINTS,d2
	moveq	#10-1,d3
.frames:
	bsr	WaitVint
	dbra	d3,.frames
	move.l	RES_VINTS,d0
	sub.l	d2,d0
	CHECK	10,"10 FRAMES 10 V-INTS"
	move.l	#_Rts,RES_VINT_VEC
	rts

VintProbe:
	move.w	VDP_HV,VINT_HV
	move.w	VDP_CTRL,VINT_STATUS
	rts

	include	"../common/end.inc"
