ENTRY(reset)
MEMORY {
    FLASH (rx)  : ORIGIN = 0x08000000, LENGTH = 4K
    RAM (rwx)   : ORIGIN = 0x20000000, LENGTH = 20K
}
stack_top = ORIGIN(RAM) + LENGTH(RAM);
SECTIONS {
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
    .vectors : { KEEP(*(.vectors)) } > FLASH
    .text : { *(.text*) *(.rodata*) . = ALIGN(4); } > FLASH
    .ram_code : { ram_code_start = .; *(.ram_code) . = ALIGN(4); ram_code_end = .; } > RAM AT > FLASH
    ram_code_load = LOADADDR(.ram_code);
    .data : { *(.data*) } > RAM AT > FLASH
    .bss (NOLOAD) : { *(.bss*) *(COMMON) } > RAM
}
ASSERT(SIZEOF(.data) == 0 && SIZEOF(.bss) == 0, "the bootloader keeps its state on the stack")
