# Calc-U-Asm

Calc-U-Asm is the assembler for the Sharp pocket computers of the 1980s. It uses one syntax for their three CPUs:
the SC61860 (PC-1360, PC-1401, PC-1402, PC-1403, PC-1403H, PC-1421), the LH5801 and LH5803 (PC-1500, PC-1500A, and
the second CPU of the PC-1600), and the Z80 (PC-1600). From a source file it writes the bytes of the program, a
listing, a symbol file and debug info. It also disassembles machine code into the same syntax, and converts sources
written for other assemblers.

The command is `cuasm`. Calc-U-Asm is part of [Calc-U-SDK](https://github.com/tinue/Calc-U-SDK), which adds the
include files of the machines, the ROM sources and the Calc-U Debugger for VS Code.
[Sharp-Data-Exchange](https://github.com/tinue/Sharp-Data-Exchange) (`sde`) sends the program to a real machine or
to an emulator.

## Quick start

Install `cuasm` from a [release](https://github.com/tinue/Calc-U-Asm/releases), with the SDK, or from source with
`cargo build --release`. Then assemble a source with a listing:

```sh
cuasm --list hello.asm          # writes hello.bin and hello.lst
```

The [quick start of the manual](https://github.com/tinue/Calc-U-Asm/blob/main/docs/manual.md#2-quick-start) has a
complete PC-1600 program to try this with, and the
[tutorial](https://github.com/tinue/Calc-U-Asm/blob/main/docs/manual.md#3-tutorial-count-down-on-the-pc-1403)
goes on from there.

## Documentation

- The [Calc-U-Asm Manual](https://github.com/tinue/Calc-U-Asm/blob/main/docs/manual.md): installation, a tutorial,
  how-to guides, and the reference of the command line, the language and the CPUs. Each
  [release](https://github.com/tinue/Calc-U-Asm/releases) has it as a PDF, `cuasm-manual.pdf`.
- The [Calc-U-Asm Syntax Reference](https://github.com/tinue/Calc-U-Asm/blob/main/docs/syntax.md): the normative
  rules of the language.
- The [changelog](https://github.com/tinue/Calc-U-Asm/blob/main/CHANGELOG.md) lists the changes of each release.
- [Developing Calc-U-Asm](https://github.com/tinue/Calc-U-Asm/blob/main/docs/development.md) describes the layout of
  the repository, the tests and the releases.

## Licence

Calc-U-Asm is licensed under GPL-3.0-or-later. See
[LICENSE](https://github.com/tinue/Calc-U-Asm/blob/main/LICENSE).
