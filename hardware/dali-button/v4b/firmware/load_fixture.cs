using System;
using System.Collections.Generic;
using Antmicro.Renode.Core;
using Antmicro.Renode.Peripherals;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Time;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    public abstract class LoadPeripheral : IDoubleWordPeripheral, IKnownSize
    {
        protected LoadPeripheral(IMachine machine) { Machine = machine; }
        public double Dilation { get; set; } = 1;
        public long Size => 0x400;
        public abstract void Reset();
        public abstract uint ReadDoubleWord(long offset);
        public abstract void WriteDoubleWord(long offset, uint value);
        protected void Later(double us, Action action)
        {
            Machine.ScheduleAction(TimeInterval.FromSeconds(us / (1e6 * Dilation)), _ => action());
        }
        protected readonly IMachine Machine;
    }

    public sealed class LoadReference : LoadPeripheral
    {
        public LoadReference(IMachine machine) : base(machine) { IRQ = new GPIO(); }
        public GPIO IRQ { get; }
        public uint ClockSpan { get; set; } = 8192;
        public uint Captures { get; private set; }
        public uint Misses { get; private set; }
        public uint MaxReadLatencyUs { get; private set; }
        public bool Enabled { get; set; } = true;

        public override void Reset()
        {
            cr = dier = sr = ccmr = ccer = option = capture = 0;
            Captures = Misses = MaxReadLatencyUs = 0;
            ++generation;
            IRQ.Set(false);
        }

        private void ScheduleCapture(int current)
        {
            Later(8e6 / 32768, () => {
                if(current != generation || (cr & 1) == 0) return;
                if(Enabled && (ccer & 1) != 0 && (ccmr & 0xd) == 0xd && option == 16)
                {
                    capture = (capture + measuredSpan / 8) & 0xffff;
                    if((sr & 2) != 0) { sr |= 512; if((dier & 2) != 0) ++Misses; }
                    sr |= 2;
                    captureAt = Machine.ElapsedVirtualTime.TimeElapsed.TotalSeconds;
                    if((dier & 2) != 0) ++Captures;
                    UpdateIRQ();
                }
                ScheduleCapture(current);
            });
        }
        private void UpdateIRQ() { IRQ.Set((sr & dier & 2) != 0); }

        public override uint ReadDoubleWord(long offset)
        {
            switch(offset)
            {
                case 0: return cr;
                case 0xc: return dier;
                case 0x10: return sr;
                case 0x18: return ccmr;
                case 0x20: return ccer;
                case 0x34: return ReadCapture();
                case 0x50: return option;
                default: return 0;
            }
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            switch(offset)
            {
                case 0:
                    if((cr & 1) == 0 && (value & 1) != 0)
                    {
                        measuredSpan = ClockSpan;
                        ScheduleCapture(++generation);
                    }
                    if((value & 1) == 0) ++generation;
                    cr = value;
                    break;
                case 0xc: dier = value; break;
                case 0x10: sr &= value; break;
                case 0x18: ccmr = value; break;
                case 0x20: ccer = value; break;
                case 0x50: option = value; break;
            }
            UpdateIRQ();
        }

        private uint ReadCapture()
        {
            if((sr & 2) != 0)
            {
                double us = (Machine.ElapsedVirtualTime.TimeElapsed.TotalSeconds - captureAt) * Dilation * 1e6;
                MaxReadLatencyUs = Math.Max(MaxReadLatencyUs, (uint)Math.Ceiling(us));
            }
            sr &= ~2u;
            UpdateIRQ();
            return capture;
        }

        private double captureAt;
        private uint cr, dier, sr, ccmr, ccer, option, capture, measuredSpan;
        private int generation;
    }

    public sealed class LoadAdc : LoadPeripheral
    {
        private const double AdcDivider = 4;
        private const double CalibrationCycles = 83;
        private const double CalibrationGuardUs = 100;
        private const double EnableCycles = 14;
        private const double TriggerPclkCycles = 16.5;
        private const double SamplingCycles = 160.5;
        private const double ConversionCycles = 12.5;
        private const double ResultPclkCycles = 8.5;
        private const ulong ClockEnableRegister = 0x40021034;
        private const uint ClockEnable = 1u << 9;

        public LoadAdc(IMachine machine) : base(machine) {}
        public uint Sense { get; set; } = 900;
        public uint Vref { get; set; } = 1500;
        public void ScheduleInput(double at, uint sense, uint reference)
        {
            Later(at, () => { Sense = sense; Vref = reference; });
        }
        public bool ConversionStalls { get; set; }
        public uint Samples { get; private set; }
        public double ClockHz { get; set; } = 4194304;

        public override void Reset()
        {
            cr = isr = cfgr = smpr = chsel = common = data = Samples = 0;
            ++generation;
        }

        private bool Clocked => (Machine.SystemBus.ReadDoubleWord(ClockEnableRegister) & ClockEnable) != 0;

        private void WhenClocked(double us, Action action)
        {
            Later(us, () => { if(Clocked) action(); });
        }

        public override uint ReadDoubleWord(long offset)
        {
            if(!Clocked) return 0;
            switch(offset)
            {
                case 0: return isr;
                case 8: return cr;
                case 0x10: return cfgr;
                case 0x14: return smpr;
                case 0x28: return chsel;
                case 0x40: isr &= ~4u; return data;
                case 0x308: return common;
                default: return 0;
            }
        }

        private void Command(uint value)
        {
            var old = cr;
            cr = value;
            if((value & 0x80000000u) != 0)
                WhenClocked(Math.Max(CalibrationGuardUs, AdcUs(CalibrationCycles)), () => cr &= ~0x80000000u);
            if((value & 2) != 0) cr &= ~3u;
            if((value & 16) != 0)
            {
                cr &= ~20u;
                ++generation;
            }
            if((value & 1) != 0 && (old & 1) == 0)
                WhenClocked(AdcUs(EnableCycles), () => { if((cr & 1) != 0) isr |= 1; });
            if((value & 4) != 0 && (old & 4) == 0 && !ConversionStalls)
                StartConversion();
        }

        private double PclkUs(double cycles) { return 1e6 * cycles / ClockHz; }
        private double AdcUs(double cycles) { return PclkUs(cycles * AdcDivider); }

        private void StartConversion()
        {
            if(cfgr != 0x80000000 || smpr != 7 || (common & 0x02400000) != 0x02400000) return;
            var channel = chsel;
            int current = ++generation;
            WhenClocked(PclkUs(TriggerPclkCycles) + AdcUs(SamplingCycles), () => {
                if(current != generation || (cr & 4) == 0) return;
                uint held = channel == 4 ? Sense : channel == (1u << 17) ? Vref : 4095u;
                WhenClocked(AdcUs(ConversionCycles) + PclkUs(ResultPclkCycles), () => Complete(current, held));
            });
        }

        private void Complete(int current, uint held)
        {
            if(current != generation || (cr & 4) == 0) return;
            data = held;
            isr |= 4;
            cr &= ~4u;
            ++Samples;
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            if(!Clocked) return;
            switch(offset)
            {
                case 0: isr &= ~value; break;
                case 8: Command(value); break;
                case 0x10: cfgr = value; break;
                case 0x14: smpr = value; break;
                case 0x28: chsel = value; break;
                case 0x308: common = value; break;
            }
        }

        private uint cr, isr, cfgr, smpr, chsel, common, data;
        private int generation;
    }

    public sealed class LoadFlash : LoadPeripheral
    {
        private const uint Pelock = 1, Locks = 7, Busy = 1, EndOfProgram = 2, WriteProtected = 1u << 8, SizeError = 1u << 10;
        private const uint FirstKey = 0x89abcdef, SecondKey = 0x02030405, FactoryOptions = 0x807000aa;

        public LoadFlash(IMachine machine) : base(machine) { Reset(); }
        public double PhaseUs { get; set; } = 3940;
        public bool FailNext { get; set; }
        public bool HoldNext { get; set; }
        public uint Programmed { get; private set; }
        public uint LockedWrites { get; private set; }
        public uint BusyWrites { get; private set; }
        public uint BusyReads { get; private set; }
        public uint Interrupted { get; private set; }
        public bool InProgress => (status & Busy) != 0;

        public override void Reset()
        {
            if(InProgress) { interrupt(); ++Interrupted; }
            control = Locks;
            status = access = 0;
            firstKeySeen = false;
            ++generation;
        }

        public bool Admit(int phases, Action store, Action tear)
        {
            if(InProgress) { ++BusyWrites; return false; }
            if((control & Pelock) != 0) { ++LockedWrites; status |= WriteProtected; return false; }
            int current = ++generation;
            interrupt = tear;
            status |= Busy;
            if(HoldNext) { HoldNext = false; return true; }
            Later(phases * PhaseUs, () => {
                if(current != generation) return;
                status &= ~Busy;
                if(FailNext) { FailNext = false; status |= SizeError; return; }
                store();
                ++Programmed;
                status |= EndOfProgram;
            });
            return true;
        }

        public void CountRead() { if(InProgress) ++BusyReads; }

        public override uint ReadDoubleWord(long offset)
        {
            switch(offset)
            {
                case 0: return access;
                case 4: return control;
                case 0x18: return status;
                case 0x1c: return FactoryOptions;
                default: return 0;
            }
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            switch(offset)
            {
                case 0: access = value; break;
                case 4: if((control & Pelock) == 0) control = value; break;
                case 0xc: Key(value); break;
                case 0x18: status &= ~(value & ~Busy); break;
            }
        }

        private void Key(uint value)
        {
            if(firstKeySeen && value == SecondKey) control &= ~Pelock;
            firstKeySeen = value == FirstKey;
        }

        private uint control, status, access;
        private bool firstKeySeen;
        private int generation;
        private Action interrupt;
    }

    public sealed class LoadEeprom : IDoubleWordPeripheral, IKnownSize
    {
        private const uint Torn = 0x5a5a5a5a;

        public LoadEeprom(LoadFlash controller) { this.controller = controller; }
        public long Size => 0x1800;
        public void Reset() {}

        public uint ReadDoubleWord(long offset)
        {
            if(offset >= Size / 2) controller.CountRead();
            return words[offset / 4];
        }

        public void WriteDoubleWord(long offset, uint value)
        {
            uint old = words[offset / 4];
            int phases = old != 0 && value != 0 ? 2 : 1;
            controller.Admit(phases, () => words[offset / 4] = value, () => words[offset / 4] = old ^ Torn);
        }

        private readonly LoadFlash controller;
        private readonly uint[] words = new uint[0x600];
    }

    public sealed class LoadTag : LoadPeripheral
    {
        public LoadTag(IMachine machine) : base(machine) { Reset(); }
        public uint WireBytes { get; private set; }
        public uint Writes { get; private set; }
        public uint TextLength => Memory[5];
        public bool RfAwake => Memory[0x2003] == 0;
        public double ClockHz { get; set; } = 4194304;
        public bool Stall { get; set; }

        public override void Reset()
        {
            Array.Clear(Memory, 0, Memory.Length);
            Memory[0x2002] = 8;
            cr = timing = flags = 0;
            WireBytes = Writes = 0;
            ++generation;
        }

        public uint Octet(int address) { return Memory[address]; }

        private void ScheduleByte()
        {
            int current = generation;
            double byteUs = 9.0 * 2 * (22 + 18) * 1e6 / ClockHz;
            Later(byteUs, () => {
                if(current != generation || Stall || cr == 0) return;
                if(receiving) flags |= 4;
                else flags |= 2;
            });
        }

        private void Start(uint value)
        {
            if((value & 0xffu) != 0xa6 || cr == 0 || timing != 0x10401115) return;
            ++generation;
            flags = 1u << 15;
            receiving = (value & 1024) != 0;
            autoend = (value & (1u << 25)) != 0;
            count = (int)((value >> 16) & 255);
            index = 0;
            ScheduleByte();
        }

        private void Advance()
        {
            ++WireBytes;
            if(++index < count) ScheduleByte();
            else if(autoend) flags = 32;
            else flags |= 64;
        }

        private void Transmit(uint value)
        {
            if((flags & 2) == 0 || receiving) return;
            flags &= ~2u;
            if(index == 0) address = (int)((value & 255) << 8);
            else if(index == 1) address |= (int)(value & 255);
            else
            {
                Memory[address++] = (byte)value;
                ++Writes;
            }
            Advance();
        }

        private uint Receive()
        {
            if((flags & 4) == 0 || !receiving) return 0;
            flags &= ~4u;
            uint value = Memory[address++];
            Advance();
            return value;
        }

        public override uint ReadDoubleWord(long offset)
        {
            switch(offset)
            {
                case 0: return cr;
                case 0x10: return timing;
                case 0x18: return flags;
                case 0x24: return Receive();
                default: return 0;
            }
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            switch(offset)
            {
                case 0: cr = value; if(cr == 0) { ++generation; flags = 0; } break;
                case 4: if((value & 8192) != 0) Start(value); break;
                case 0x10: timing = value; break;
                case 0x1c: flags &= ~value; break;
                case 0x28: Transmit(value); break;
            }
        }

        private uint cr, timing, flags;
        private bool receiving, autoend;
        private int address, count, index, generation;
        private readonly byte[] Memory = new byte[0x2100];
    }
}
