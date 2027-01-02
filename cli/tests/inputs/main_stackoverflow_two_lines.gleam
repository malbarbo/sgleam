pub type Tree {
  Leaf
  Node(Int, Tree, Tree)
}

pub fn size(t: Tree) -> Int {
  case t {
    Leaf -> 1 + size(Node(1, Leaf, Leaf))
    Node(_, l, r) -> {
      let a = size(l)
      let b = size(r)
      1 + a + b
    }
  }
}

pub fn main() {
  size(Leaf)
}
