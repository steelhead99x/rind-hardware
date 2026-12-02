/* SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0 */
/* STM32F411CE: 512 KB flash, 128 KB SRAM. The system-memory ROM bootloader
   (0x1FFF0000) is not in this map. This image occupies the application
   flash from the start, so flashing it replaces Betaflight. */
MEMORY
{
  FLASH : ORIGIN = 0x08000000, LENGTH = 512K
  RAM   : ORIGIN = 0x20000000, LENGTH = 128K
}
