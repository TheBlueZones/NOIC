package dev.noic.ledger;

import org.apache.ibatis.annotations.Param;

public interface Catalog {
    String name(@Param("id") int id);
}
