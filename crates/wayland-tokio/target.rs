macro_rules! all_the_tuples {
    ($name:ident
     for
    (
        $list_0:ident, $list_1:ident, $list_2:ident, $list_3:ident,
        $list_4:ident, $list_5:ident, $list_6:ident, $list_7:ident,
        $list_8:ident, $list_9:ident, $list_a:ident, $list_b:ident,
        $list_c:ident, $list_d:ident, $list_e:ident, $list_f:ident,
    )
    (
        $type_0:ident, $type_1:ident, $type_2:ident, $type_3:ident,
        $type_4:ident, $type_5:ident, $type_6:ident, $type_7:ident,
        $type_8:ident, $type_9:ident, $type_a:ident, $type_b:ident,
        $type_c:ident, $type_d:ident, $type_e:ident, $type_f:ident,
    )
    { $($tt_0:tt)*   }
    { $($tt_else:tt)*}
    ) => {
        $name!{
            (0x0, $list_0):
            (0x0, $type_0 $($tt_0)*),   
        }
        $name!{
            (0x1, $list_1):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*),
        }
        $name!{
            (0x2, $list_2):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*),
        }
        $name!{
            (0x3, $list_3):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
        }
        $name!{
            (0x4, $list_4):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*),
        }
        $name!{
            (0x5, $list_5):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*),
        }
        $name!{
            (0x6, $list_6):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*),
        }
        $name!{
            (0x7, $list_7):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
        }
        $name!{
            (0x8, $list_8):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*),
        }
        $name!{
            (0x9, $list_9):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*),
        }
        $name!{
            (0xa, $list_a):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*),
        }
        $name!{
            (0xb, $list_b):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*), (0xb, $type_b $($tt_else)*),
        }
        $name!{
            (0xc, $list_c):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*), (0xb, $type_b $($tt_else)*),
            (0xc, $type_c $($tt_else)*),
        }
        $name!{
            (0xd, $list_d):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*), (0xb, $type_b $($tt_else)*),
            (0xc, $type_c $($tt_else)*), (0xd, $type_d $($tt_else)*),
        }
        $name!{
            (0xe, $list_e):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*), (0xb, $type_b $($tt_else)*),
            (0xc, $type_c $($tt_else)*), (0xd, $type_d $($tt_else)*), (0xe, $type_e $($tt_else)*),
        }
        $name!{
            (0xf, $list_f):
            (0x0, $type_0 $($tt_0)*),    (0x1, $type_1 $($tt_else)*), (0x2, $type_2 $($tt_else)*), (0x3, $type_3 $($tt_else)*),
            (0x4, $type_4 $($tt_else)*), (0x5, $type_5 $($tt_else)*), (0x6, $type_6 $($tt_else)*), (0x7, $type_7 $($tt_else)*),
            (0x8, $type_8 $($tt_else)*), (0x9, $type_9 $($tt_else)*), (0xa, $type_a $($tt_else)*), (0xb, $type_b $($tt_else)*),
            (0xc, $type_c $($tt_else)*), (0xd, $type_d $($tt_else)*), (0xe, $type_e $($tt_else)*), (0xf, $type_f $($tt_else)*),
        }
    };
}