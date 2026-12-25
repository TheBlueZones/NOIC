package dev.noic.ledger;

import org.springframework.stereotype.Service;

@Service
public class PriceService implements Pricing {
    @Override
    public int amount(Product product, int units) {
        int each = product.getPrice();
        int total = Math.multiplyExact(each, units);
        return total;
    }
}
