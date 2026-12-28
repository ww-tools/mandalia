/** The picture a product has in its browser tab. Decoration: its name always stands beside it. */
export function ProductMark({ of }: { of: string }) {
  return <img className="product-mark" alt="" width={24} height={24} src={`/api/v1/products/${of}/icon`} />;
}
