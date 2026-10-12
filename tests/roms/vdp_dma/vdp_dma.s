; vdp_dma.md (MIT): VDP DMA, self-checking (MacDonald's VDP document, "DMA"): 68000 memory to
; VRAM (from ROM and from RAM), to CRAM and VSRAM, VRAM fill and VRAM copy.

TEST_NAME	macro
	dc.b	"VDP DMA"
	endm

	include	"../common/plum.inc"

RAM_SRC		equ	$FF0200

; DMA_SRC source, words: the source and length registers for a 68000 transfer
DMA_SRC		macro
	move.w	#$9300+((\2)&$FF),(a5)
	move.w	#$9400+(((\2)>>8)&$FF),(a5)
	move.w	#$9500+(((\1)>>1)&$FF),(a5)
	move.w	#$9600+(((\1)>>9)&$FF),(a5)
	move.w	#$9700+(((\1)>>17)&$7F),(a5)
	endm

; READ_VRAM addr: the word at a VRAM address into d0.l
READ_VRAM	macro
	move.l	#(((\1)&$3FFF)<<16|((\1)>>14)),(a5)
	moveq	#0,d0
	move.w	(a6),d0
	endm

Main:
	lea	VDP_CTRL,a5
	lea	VDP_DATA,a6

	; ROM to VRAM $2000, 8 words
	DMA_SRC	RomData,8
	move.l	#$60000080,(a5)		; VRAM write $2000, DMA
	READ_VRAM $2000
	CHECK	$0123,"ROM TO VRAM FIRST WORD"
	READ_VRAM $200E
	CHECK	$CDEF,"ROM TO VRAM LAST WORD"

	; the data port carries on where the DMA stopped
	DMA_SRC	RomData,2
	move.l	#$60200080,(a5)		; VRAM write $2020, DMA, 2 words
	move.w	#$BEEF,(a6)		; lands at $2024
	READ_VRAM $2024
	CHECK	$BEEF,"DATA PORT CONTINUES AFTER DMA"

	; RAM to VRAM $2100, 4 words
	move.l	#$11112222,RAM_SRC
	move.l	#$33334444,RAM_SRC+4
	DMA_SRC	RAM_SRC,4
	move.l	#$61000080,(a5)		; VRAM write $2100, DMA
	READ_VRAM $2104
	CHECK	$3333,"RAM TO VRAM"

	; ROM to CRAM colours 32-35
	DMA_SRC	RomColours,4
	move.l	#$C0400080,(a5)		; CRAM write $40, DMA
	move.l	#$00460020,(a5)		; CRAM read colour 35
	moveq	#0,d0
	move.w	(a6),d0
	andi.w	#$0EEE,d0
	CHECK	$0E00,"ROM TO CRAM"

	; ROM to VSRAM entries 4-5
	DMA_SRC	RomData,2
	move.l	#$40080090,(a5)		; VSRAM write $08, DMA
	move.l	#$000A0010,(a5)		; VSRAM read entry 5
	moveq	#0,d0
	move.w	(a6),d0
	andi.w	#$07FF,d0
	CHECK	$0567,"ROM TO VSRAM"
	move.l	#$40080010,(a5)
	move.l	#0,(a6)

	; VRAM fill: 16 bytes of $AA from $3000 (auto-increment 1)
	move.w	#$8F01,(a5)
	move.w	#$9310,(a5)
	move.w	#$9400,(a5)
	move.w	#$9780,(a5)		; fill
	move.l	#$70000080,(a5)		; VRAM write $3000, DMA
	move.w	#$AA00,(a6)
	bsr	WaitDma			; a fill runs after the write; the port must wait for it
	move.w	#$8F02,(a5)
	READ_VRAM $3004
	CHECK	$AAAA,"VRAM FILL"
	READ_VRAM $300A
	CHECK	$AAAA,"VRAM FILL ALL ALONG"
	READ_VRAM $3014
	CHECK	0,"VRAM FILL STOPS"

	; VRAM copy: the 16 bytes at $2000 to $4000
	move.w	#$8F01,(a5)
	move.w	#$9310,(a5)
	move.w	#$9400,(a5)
	move.w	#$9500,(a5)		; source $2000
	move.w	#$9620,(a5)
	move.w	#$97C0,(a5)		; copy
	move.l	#$000000C1,(a5)		; VRAM $4000, copy
	bsr	WaitDma
	move.w	#$8F02,(a5)
	READ_VRAM $4000
	CHECK	$0123,"VRAM COPY FIRST WORD"
	READ_VRAM $400E
	CHECK	$CDEF,"VRAM COPY LAST WORD"

	; DMA off (register 1 bit 4): a DMA command is a plain write
	move.w	#$8164,(a5)
	DMA_SRC	RomData,8
	move.l	#$62000080,(a5)		; VRAM write $2200 with CD5
	move.w	#$5A5A,(a6)
	move.w	#$8174,(a5)
	READ_VRAM $2202
	CHECK	0,"NO DMA WHEN DISABLED"
	rts

	even
RomData:	dc.w	$0123,$4567,$89AB,$CDEF,$0123,$4567,$89AB,$CDEF
RomColours:	dc.w	$000E,$00E0,$0E00,$0E00

; WaitDma: until the status register's DMA busy flag (bit 1) clears. Fill and copy run in the
; VDP's access slots after the command; the data port must not be used until they end (Genesis
; Software Manual).
WaitDma:
	move.w	(a5),d0
	btst	#1,d0
	bne.s	WaitDma
	rts

	include	"../common/end.inc"
