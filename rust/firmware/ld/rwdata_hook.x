/* Constants, and the lookup tables that stay in RAM because they are needed all the time: those of
   interrupts, of the network, and of the inner loops for making chunks. By default, all of them
   would be there, and the stack would be 5 KB smaller. */
*(.rodata.*_esp_hal_internal_handler*)
*(.rodata.cst*)
*(.rodata..Lswitch.table.__level_*)
*(.rodata..Lswitch.table.*7esp_hal*)
*(.rodata..Lswitch.table.*8esp_rtos*)
*(.rodata..Lswitch.table.*9esp_radio4wifi10os_adapter*)
*(.rodata..Lswitch.table.*9esp_radio4wifi8internal*)
*(.rodata..Lswitch.table.*16embassy_executor*)
*(.rodata..Lswitch.table.*7smoltcp*)
*(.rodata..Lswitch.table.*7mc_land5noise*)
*(.rodata..Lswitch.table.*7mc_land7deflate*)
*(.rodata..Lswitch.table.*7mc_land5chunk*)
*(.rodata..Lswitch.table.*7mc_land7terrain*)
