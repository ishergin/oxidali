ENTRY(reset)
MEMORY {
    SLOT (rx)   : ORIGIN = 0x08001000, LENGTH = 735 * 128
    RAM (rwx)   : ORIGIN = 0x20000000, LENGTH = 20K
}
stack_top = ORIGIN(RAM) + LENGTH(RAM);
stack_reserve = 8K;
SECTIONS {
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
    .vectors : { KEEP(*(.vectors)) } > SLOT
    .image_header : { KEEP(*(.image_header)) } > SLOT
    .text : { *(.text*) *(.rodata*) . = ALIGN(4); } > SLOT
    .data : { *(.data*) } > RAM AT > SLOT
    .bss (NOLOAD) : { . = ALIGN(4); bss_start = .; *(.bss*) *(COMMON) . = ALIGN(4); bss_end = .; } > RAM
}
ASSERT(ADDR(.image_header) == ORIGIN(SLOT) + 0xC0, "the bootloader and package.py read the header here")
ASSERT(SIZEOF(.data) == 0, "initialize RAM .data before use")
ASSERT(bss_end + stack_reserve <= stack_top, "the stack keeps its reserve")
