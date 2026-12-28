import { Link } from "../../../vendor/petal/ui";
import type { ProductCard } from "../api/types/ProductCard.ts";
import { go } from "../data/url.ts";

/** Beside the choice of a product: the way to its own page. Nothing while none is chosen. */
export function AboutProduct({ products, chosen }: { products: readonly ProductCard[]; chosen: string | null }) {
  const product = products.find((p) => p.key === chosen);
  if (product === undefined) return null;
  return (
    <Link go={go} href={`/products/${product.key}`} className="button bare">
      About {product.name}
    </Link>
  );
}
