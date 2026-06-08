pub struct IterMapFn<Iter, F> {
    iter: Iter,
    f: F,
}

pub trait IteratorExt: Iterator + Sized {
    fn iter_flat_map<F, Item>(self, f: F) -> IterMapFn<Self, F>
    where
        F: FnMut(&mut Self) -> Option<Item>,
    {
        IterMapFn { iter: self, f }
    }
}
impl<I: Iterator> IteratorExt for I {}

impl<Iter, F, Item> Iterator for IterMapFn<Iter, F>
where
    Iter: Iterator,
    F: FnMut(&mut Iter) -> Option<Item>,
{
    type Item = Item;

    fn next(&mut self) -> Option<Self::Item> {
        let Self { iter, f } = self;
        f(iter)
    }
}
