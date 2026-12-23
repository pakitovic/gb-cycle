use super::*;

/// Runs one instruction and checks every write that `announced_write` reports against the bus write that ends the same M-cycle.
fn check_instruction(program: [u8; 3]) -> usize {
    let mut cpu = CpuCore::new(ConsoleModel::GameBoy);
    cpu.apply_startup_state(CpuStartupState {
        a: 0x5A,
        b: 0x81,
        c: 0x42,
        d: 0x93,
        e: 0x24,
        h: 0xC1,
        l: 0x35,
        sp: 0xDFF7,
        pc: 0x0100,
        ..CpuStartupState::power_on_reset()
    });

    let mut announced_writes = 0;
    let mut announced = None;
    for t_cycle in 0..24 {
        if t_cycle % 4 == 0 {
            announced = cpu.announced_write();
            if t_cycle != 0 && cpu.execution_state() == CpuExecutionState::fetch_opcode() {
                break;
            }
        } else if announced.is_some() {
            assert_eq!(
                cpu.announced_write()
                    .map(|write| (write.address, write.value)),
                announced.map(|write| (write.address, write.value)),
                "{program:02X?} must announce the same write on the whole M-cycle"
            );
        }
        let remaining = cpu.announced_write().map(|write| write.t_cycles_to_commit);
        assert_eq!(remaining, announced.map(|_| 3 - t_cycle % 4));

        let mut committed = None;
        cpu.tick_t_cycle(|operation| match operation {
            CpuExternalOperation::Bus(CpuBusOperation::Read { address }) => Some(
                program
                    .get(usize::from(address.wrapping_sub(0x0100)))
                    .copied()
                    .unwrap_or(0x7C),
            ),
            CpuExternalOperation::Bus(CpuBusOperation::Write { address, value }) => {
                committed = Some((address, value));
                None
            }
            _ => Some(0),
        });
        if t_cycle % 4 == 3
            && let Some(announced) = announced
        {
            assert_eq!(committed, Some((announced.address, announced.value)));
            announced_writes += 1;
        } else if !pushes_pc(program[0]) {
            assert_eq!(
                committed, None,
                "{program:02X?} wrote without announcing it"
            );
        }
    }
    announced_writes
}

const fn pushes_pc(opcode: u8) -> bool {
    matches!(opcode, 0xC4 | 0xCC | 0xCD | 0xD4 | 0xDC) || opcode & 0xC7 == 0xC7
}

#[test]
fn every_store_announces_its_write_for_the_whole_m_cycle() {
    let base_writes: usize = (0..=0xFF)
        .filter(|opcode| *opcode != 0xCB)
        .map(|opcode| check_instruction([opcode, 0x40, 0xFF]))
        .sum();
    // LD (HL),r x7, LD (HL),n, LD (rr),A x4, LD (nn),A, LDH x2, INC/DEC (HL), LD (nn),SP x2, PUSH x8.
    assert_eq!(base_writes, 7 + 1 + 4 + 1 + 2 + 2 + 2 + 8);

    let cb_writes: usize = (0..=0xFF)
        .map(|opcode| check_instruction([0xCB, opcode, 0x00]))
        .sum();
    assert_eq!(cb_writes, 24);
}
