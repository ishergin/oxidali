ENTRY(reset)
SECTIONS {
  . = 0x20000000;
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
  .vectors : { KEEP(*(.vectors)) }
  .text : { *(.text*) *(.rodata*) }
  .data : { *(.data*) }
  .bss : { *(.bss*) }
}
