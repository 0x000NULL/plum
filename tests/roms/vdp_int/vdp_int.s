; vdp_int.md (MIT): the VDP's interrupts, self-checking (MacDonald's VDP document, "Interrupts":
; the H-interrupt counter is decremented on lines 0-224 and reloaded from register 10 on the
; others; an underflow raises the H-interrupt).

TEST_NAME	macro
	dc.b	"VDP INTERRUPTS"
	endm

	include	"../common/plum.inc"

HINT_V		equ	TEST_RAM		; the V counter, read in the H-int handler

; HINTS_PER_FRAME counter: H-ints counted from one V-int to the next with register 10 = counter
HINTS_PER_FRAME	macro
	move.w	#$8A00+(\1),(a5)
	bsr	WaitVint
	bsr	WaitVint		; the counter is reloaded through a whole V-blank
	clr.l	RES_HINTS
	bsr	WaitVint
	move.l	RES_HINTS,d0
	endm

Main:
	lea	VDP_CTRL,a5
	move.w	#$2000,sr
	move.w	#$8014,(a5)		; H-int on

	HINTS_PER_FRAME 0
	CHECK	225,"COUNTER 0: 225 H-INTS A FRAME"
	HINTS_PER_FRAME 3
	CHECK	56,"COUNTER 3: 56"
	HINTS_PER_FRAME 223
	CHECK	1,"COUNTER 223: 1"
	HINTS_PER_FRAME 224
	CHECK	1,"COUNTER 224: 1"
	HINTS_PER_FRAME 225
	CHECK	0,"COUNTER 225: NONE"

	; the H-int's line (counter 150: once a frame, on line 150)
	move.l	#HintProbe,RES_HINT_VEC
	HINTS_PER_FRAME 150
	moveq	#0,d0
	move.b	HINT_V,d0
	CHECK	150,"COUNTER 150: ON LINE 150"
	move.l	#_Rts,RES_HINT_VEC

	; H-int off
	move.w	#$8004,(a5)
	HINTS_PER_FRAME 0
	CHECK	0,"H-INT OFF: NONE"

	; masked by SR, then taken once the mask drops
	move.w	#$8014,(a5)
	move.w	#$8A00,(a5)
	move.w	#$2400,sr
	clr.l	RES_HINTS
.line:	cmpi.b	#$10,VDP_HV
	bne.s	.line
	move.l	RES_HINTS,d0
	CHECK	0,"MASKED BY SR"
	; printing the check takes lines (its words queue in the VDP's FIFO): unmask at the start
	; of a line, so the handler is done before the next line's H-int
.line2:	cmpi.b	#$40,VDP_HV
	bne.s	.line2
	move.w	#$2300,sr
	nop
	move.l	RES_HINTS,d0
	CHECK	1,"TAKEN ONCE UNMASKED"
	move.w	#$2000,sr
	move.w	#$8004,(a5)

	; V-int off: no V-ints for 3 frames
	move.w	#$8154,(a5)
	clr.l	RES_VINTS
	moveq	#3-1,d2
.frame:	cmpi.b	#$E8,VDP_HV
	bne.s	.frame
.leave:	cmpi.b	#$E8,VDP_HV
	beq.s	.leave
	dbra	d2,.frame
	move.l	RES_VINTS,d0
	CHECK	0,"V-INT OFF: NONE"
	move.w	#$8174,(a5)
	bsr	WaitVint
	moveq	#1,d0
	CHECK	1,"V-INT BACK ON"
	rts

HintProbe:
	move.b	VDP_HV,HINT_V
	rts

	include	"../common/end.inc"
