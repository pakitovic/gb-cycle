use super::*;

impl Ppu {
    /// Applies a DMG palette write. The modeled pipeline outputs pixels ahead of the palette lookup, so the write also reaches the pixels output within that lead.
    pub(in crate::ppu) fn write_dmg_palette_register(
        &mut self,
        register: PpuPaletteRegister,
        value: u8,
    ) {
        let previous = self.visible_palette_register_value(register);
        self.write_palette_register_storage(register, value);
        if self.palette_write_reaches_output() {
            self.apply_palette_write_to_pipeline_lead(register, previous, value);
        }
    }
}
