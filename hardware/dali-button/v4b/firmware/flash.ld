ENTRY(reset)
MEMORY {
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 192K
    RAM (rwx)   : ORIGIN = 0x20000000, LENGTH = 20K
}
stack_top = ORIGIN(RAM) + LENGTH(RAM);
SECTIONS {
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
    .vectors : { KEEP(*(.vectors)) } > FLASH
    .text : { *(.text*) *(.rodata*) } > FLASH
    .data : { *(.data*) } > RAM AT > FLASH
    .bss (NOLOAD) : { . = ALIGN(4); bss_start = .; *(.bss*) *(COMMON) . = ALIGN(4); bss_end = .; } > RAM
}
ASSERT(SIZEOF(.data) == 0, "initialize RAM .data before use")
